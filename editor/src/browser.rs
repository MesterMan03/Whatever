use super::*;

pub(super) fn file_order(name: &str, directory: bool) -> (bool, String, String, String) {
    let file = Path::new(name);
    (
        !directory,
        if directory {
            String::new()
        } else {
            file.extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        },
        file.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase(),
        name.to_lowercase(),
    )
}

// Keep full timestamps in Copy log, but leave room for the message on screen.
fn console_text(line: &str) -> egui::RichText {
    let text = if let Some((stamp, message)) = line.split_once(' ')
        && stamp.as_bytes().get(10) == Some(&b'T')
        && stamp.ends_with('Z')
        && let Some(time) = stamp.get(11..19)
        && time.as_bytes().get(2) == Some(&b':')
        && time.as_bytes().get(5) == Some(&b':')
    {
        let body = message.trim_start();
        format!("{time}   {}", body.strip_prefix("INFO ").unwrap_or(body))
    } else {
        line.to_owned()
    };
    let lower = text.to_ascii_lowercase();
    let color = if line.starts_with("> ") {
        studio::BLUE
    } else if lower.contains("error") || lower.contains("failed") {
        egui::Color32::LIGHT_RED
    } else if lower.contains("warn") {
        egui::Color32::LIGHT_YELLOW
    } else if line.starts_with("Build complete") || line.starts_with("Changes checked") {
        egui::Color32::from_rgb(122, 221, 172)
    } else {
        studio::DIM
    };
    egui::RichText::new(text).monospace().color(color)
}

pub(super) fn kind(name: &str) -> (&'static str, egui::Color32) {
    let (label, color) = match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "wmat" => ("MATERIAL", [224, 172, 102]),
        "wgsl" => ("SHADER", [177, 135, 235]),
        "ttf" | "otf" => ("Aa", [229, 177, 117]),
        "json" => ("JSON", [231, 191, 98]),
        "toml" => ("TOML", [174, 190, 211]),
        "wproject" => ("MOD", [145, 171, 209]),
        "txt" | "md" => ("TEXT", [177, 190, 204]),
        "gltf" | "glb" | "obj" | "blend" => ("3D", [113, 194, 222]),
        "png" | "jpg" | "jpeg" => ("IMAGE", [126, 202, 151]),
        "wscene" => ("SCENE", [133, 177, 245]),
        "wprefab" => ("PREFAB", [100, 211, 180]),
        "wasset" => ("LIBRARY", [222, 177, 92]),
        "ts" | "tsx" | "mts" | "cts" => ("TS", [130, 174, 238]),
        "js" | "jsx" | "mjs" | "cjs" => ("JS", [245, 196, 100]),
        _ => ("FILE", [155, 165, 180]),
    };
    (label, egui::Color32::from_rgb(color[0], color[1], color[2]))
}
fn folder_icon(ui: &egui::Ui, rect: egui::Rect) {
    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(30.0, 21.0));
    ui.painter().rect_filled(
        egui::Rect::from_min_size(r.min - egui::vec2(0.0, 4.0), egui::vec2(14.0, 8.0)),
        2.0,
        egui::Color32::from_rgb(195, 149, 68),
    );
    ui.painter()
        .rect_filled(r, 3.0, egui::Color32::from_rgb(228, 181, 88));
}
pub(super) fn icon(ui: &egui::Ui, c: egui::Pos2, r: f32, name: &str) {
    use egui::{Color32, Rect, Stroke, vec2};
    let (kind, color) = kind(name);
    let p = ui.painter();
    let at = |x: f32, y: f32| c + vec2(x * r, y * r);
    let stroke = Stroke::new((r * 0.13).max(1.2), color);
    let ink = Color32::from_rgb(19, 26, 38);
    let rect = Rect::from_center_size(c, vec2(2. * r, 2. * r));
    let line = |a, b| {
        p.line_segment([a, b], stroke);
    };
    match kind {
        "3D" | "PREFAB" | "LIBRARY" => {
            p.add(egui::Shape::convex_polygon(
                vec![at(0., -1.), at(0.9, -0.5), c, at(-0.9, -0.5)],
                color.gamma_multiply(0.7),
                Stroke::NONE,
            ));
            p.add(egui::Shape::convex_polygon(
                vec![at(-0.9, -0.5), c, at(0., 1.), at(-0.9, 0.5)],
                color.gamma_multiply(0.3),
                Stroke::NONE,
            ));
            studio::cube(ui, c, r, color);
            if kind == "PREFAB" && r > 9. {
                let s = at(0.78, 0.68);
                p.circle_filled(s, 5.6, ink);
                p.circle_stroke(s, 4., stroke);
                p.circle_filled(s, 1.4, color);
            }
        }
        "TS" | "JS" | "JSON" => {
            p.rect_filled(rect, 3., color);
            p.text(
                c + vec2(0., r * 0.06),
                egui::Align2::CENTER_CENTER,
                if kind == "JSON" { "{}" } else { kind },
                egui::FontId::monospace(r * 1.14),
                ink,
            );
        }
        "TOML" => {
            for (x, y) in [(-0.38, -0.72), (0.4, 0.), (-0.18, 0.72)] {
                line(at(-0.93, y), at(0.93, y));
                p.circle_filled(at(x, y), r * 0.29, ink);
                p.circle_stroke(at(x, y), r * 0.21, stroke);
            }
        }
        "IMAGE" | "SCENE" => {
            p.rect_stroke(rect, 3., stroke, egui::StrokeKind::Inside);
            p.circle_filled(at(0.36, -0.39), r * 0.2, color);
            p.add(egui::Shape::line(
                vec![
                    at(-0.89, 0.43),
                    at(-0.36, -0.27),
                    at(0.1, 0.32),
                    at(0.36, 0.07),
                    at(0.9, 0.65),
                ],
                stroke,
            ));
        }
        "MOD" => {
            // Share one Studio texture per egui context across the toolbar,
            // welcome screen and project files.
            let key = egui::Id::new("studio_icon");
            let texture = ui
                .ctx()
                .data(|d| d.get_temp::<egui::TextureHandle>(key))
                .unwrap_or_else(|| {
                    let rgba = engine::project::default_icon_rgba(64);
                    let image = egui::ColorImage::from_rgba_unmultiplied([64, 64], &rgba);
                    let texture =
                        ui.ctx()
                            .load_texture("Studio icon", image, egui::TextureOptions::LINEAR);
                    ui.ctx().data_mut(|d| d.insert_temp(key, texture.clone()));
                    texture
                });
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        "SHADER" => {
            for (x, y) in [(0., -1.), (1., 0.), (0., 1.), (-1., 0.)] {
                line(at(x, y), at(-y * 0.3 + x * 0.3, x * 0.3 + y * 0.3));
                line(at(x, y), at(y * 0.3 + x * 0.3, -x * 0.3 + y * 0.3));
            }
        }
        "Aa" => {
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "Aa",
                egui::FontId::proportional(r * 1.45),
                color,
            );
        }
        _ => {
            p.add(egui::Shape::closed_line(
                vec![
                    at(-0.75, -1.),
                    at(0.24, -1.),
                    at(0.75, -0.49),
                    at(0.75, 1.),
                    at(-0.75, 1.),
                ],
                stroke,
            ));
            for y in [-0.3, 0.1, 0.5] {
                line(at(-0.45, y), at(if y > 0.4 { 0.14 } else { 0.45 }, y));
            }
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum BrowserTab {
    #[default]
    Assets,
    Log,
}

impl Editor {
    pub(super) fn reference_allowed(&self, namespace: &str) -> bool {
        let owner = self
            .document
            .as_ref()
            .and_then(|doc| {
                let path = engine::project::portable_path(&doc.path);
                self.mod_roots
                    .iter()
                    .filter(|(_, root)| path.starts_with(engine::project::portable_path(root)))
                    .max_by_key(|(_, root)| root.components().count())
                    .map(|(id, _)| id)
            })
            .or_else(|| self.mod_roots.get(self.active_mod).map(|(id, _)| id));
        owner.is_some_and(|id| {
            id == namespace
                || self
                    .mod_dependencies
                    .get(id)
                    .is_some_and(|deps| deps.iter().any(|dep| dep == namespace))
        })
    }

    pub(super) fn browser_ui(&mut self, ui: &mut egui::Ui) {
        if self.has_dialog() {
            ui.disable();
        }
        ui.set_min_height(ui.available_height());
        ui.horizontal(|ui| {
            if studio::tab(ui, "Files", self.browser_tab == BrowserTab::Assets) {
                self.browser_tab = BrowserTab::Assets
            }
            if studio::tab(ui, "Console", self.browser_tab == BrowserTab::Log) {
                self.browser_tab = BrowserTab::Log
            }
            if self.browser_tab == BrowserTab::Assets {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.studio.root.is_none() {
                        let active = self
                            .mod_roots
                            .get(self.active_mod)
                            .map(|p| p.0.clone())
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("active_mod")
                            .width(97.)
                            .selected_text(&active)
                            .show_ui(ui, |ui| {
                                for (i, (id, _)) in self.mod_roots.iter().enumerate() {
                                    if ui.selectable_value(&mut self.active_mod, i, id).clicked() {
                                        self.browser_path.clear();
                                        self.studio.invalidate_assets();
                                    }
                                }
                            });
                        if ui
                            .button("Settings")
                            .on_hover_text("Mod settings")
                            .clicked()
                        {
                            let result = self.edit_mod();
                            self.report(result);
                        }
                        ui.menu_button("Create", |ui| {
                            if ui.button("Folder").clicked() {
                                self.begin_asset_action(
                                    &active,
                                    &self.browser_path.clone(),
                                    super::asset_actions::AssetOperation::Folder,
                                );
                                ui.close_kind(egui::UiKind::Menu);
                            }
                            if ui.button("Script").clicked() {
                                let result = self.new_script();
                                self.report(result);
                                ui.close_kind(egui::UiKind::Menu);
                            }
                            if ui.button("Scene").clicked() {
                                let result = self.action(Action::NewScene);
                                self.report(result);
                                ui.close_kind(egui::UiKind::Menu);
                            }
                            if ui.button("Prefab from selection…").clicked() {
                                let result = self.action(Action::SavePrefab);
                                self.report(result);
                                ui.close_kind(egui::UiKind::Menu);
                            }
                            if ui.button("Import asset library…").clicked() {
                                let result = self.action(Action::ImportLibrary);
                                self.report(result);
                                ui.close_kind(egui::UiKind::Menu);
                            }
                        });
                        if ui
                            .button("Refresh")
                            .on_hover_text("Refresh files and component types")
                            .clicked()
                        {
                            let result = self.refresh_resources();
                            self.report(result);
                        }
                    }
                    if self.studio.root.is_some() {
                        if ui.button("New script").clicked() {
                            let r = self.new_script();
                            self.report(r);
                        }
                        if ui.button("Refresh").clicked() {
                            let r = self
                                .refresh_workspace()
                                .and_then(|_| self.refresh_target_types())
                                .and_then(|_| self.reload_mod_scene());
                            self.report(r)
                        }
                    }
                    ui.add(
                        studio::input(&mut self.asset_search)
                            .hint_text("Search files")
                            .desired_width((ui.available_width() - 12.).clamp(54., 190.)),
                    );
                });
            } else {
                if ui.button("Clear").clicked() {
                    self.logs.clear();
                }
                if ui.button("Copy log").clicked() {
                    ui.ctx().copy_text(self.logs.join("\n"));
                }
                self.server_controls(ui);
            }
        });
        ui.add_space(4.0);
        ui.separator();
        if self.browser_tab == BrowserTab::Log {
            let controls = if self.studio.server.is_some() {
                ui.spacing().interact_size.y + ui.spacing().item_spacing.y + 6.
            } else {
                0.
            };
            egui::ScrollArea::vertical()
                .id_salt("editor_log")
                .max_height((ui.available_height() - controls).max(28.))
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if self.logs.is_empty() {
                        ui.weak("Play and Build output appears here. Test server runs the game's commands without opening a window.");
                    }
                    for line in &self.logs {
                        ui.add(
                            egui::Label::new(console_text(line))
                                .wrap()
                                .selectable(true),
                        );
                    }
                });
            self.server_command(ui);
            return;
        }
        if self.studio.root.is_some() {
            self.mod_files(ui);
            return;
        }
        ui.vertical(|ui| {
            let active = self
                .mod_roots
                .get(self.active_mod)
                .map(|(id, _)| id.clone())
                .unwrap_or_default();
            if !self.browser_path.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if !self.browser_path.is_empty() && ui.button(&active).clicked() {
                        self.browser_path.clear();
                    }
                    let mut path = String::new();
                    for part in self
                        .browser_path
                        .clone()
                        .split('/')
                        .filter(|v| !v.is_empty())
                    {
                        ui.label("/");
                        if !path.is_empty() {
                            path.push('/');
                        }
                        path.push_str(part);
                        if ui.button(part).clicked() {
                            self.browser_path = path.clone();
                        }
                    }
                });
            }
            let prefix = if self.browser_path.is_empty() {
                String::new()
            } else {
                format!("{}/", self.browser_path)
            };
            let query = self.asset_search.to_lowercase();
            let items: Vec<_> = self
                .resources
                .iter()
                .filter(|r| r.mod_id == active)
                .filter_map(|r| {
                    let name = if query.is_empty() {
                        let tail = r.relative.strip_prefix(&prefix)?;
                        if tail.contains('/') {
                            return None;
                        }
                        tail.to_owned()
                    } else {
                        if !r.relative.to_lowercase().contains(&query) {
                            return None;
                        }
                        r.relative.clone()
                    };
                    Some((
                        name,
                        r.relative.clone(),
                        r.path.clone(),
                        r.uri.clone(),
                        r.directory,
                        r.scene,
                    ))
                })
                .collect();
            egui::ScrollArea::vertical()
                .id_salt("folder_contents")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if items.is_empty() {
                        ui.weak("No matching files. Use Create to add a folder, script, or scene.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (name, relative, path, uri, directory, scene) in items {
                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(120.0, 75.0),
                                egui::Sense::click_and_drag(),
                            );
                            if response.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    4.0,
                                    egui::Color32::from_rgb(44, 51, 64),
                                );
                            }
                            let bg = egui::Rect::from_min_size(rect.min, egui::vec2(120., 47.));
                            ui.painter()
                                .rect_filled(bg, 4., egui::Color32::from_rgb(18, 21, 25));
                            ui.painter().rect_stroke(
                                bg,
                                4.,
                                egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(53, 59, 68)),
                                egui::StrokeKind::Inside,
                            );
                            if directory {
                                folder_icon(ui, bg);
                            } else if ui.is_rect_visible(bg) {
                                let root = self.mod_roots.get(self.active_mod).map(|m| m.1.clone());
                                if !root.is_some_and(|root| {
                                    self.draw_thumbnail(ui, bg, &root, &relative)
                                }) {
                                    icon(ui, bg.center(), 14., &name);
                                }
                            }
                            tile_label(ui, rect, name.rsplit('/').next().unwrap_or(&name));
                            let response = response.on_hover_text(if uri.is_empty() {
                                display_path(&path)
                            } else {
                                uri.clone()
                            });
                            if !directory && !uri.is_empty() {
                                response.dnd_set_drag_payload(uri.clone());
                            }
                            response.context_menu(|ui| {
                                for (label, operation) in [
                                    ("Rename…", super::asset_actions::AssetOperation::Rename),
                                    ("Move…", super::asset_actions::AssetOperation::Move),
                                    ("Delete…", super::asset_actions::AssetOperation::Delete),
                                ] {
                                    if ui
                                        .add_enabled(
                                            self.live.is_none() && self.job.is_none(),
                                            egui::Button::new(label),
                                        )
                                        .clicked()
                                    {
                                        self.begin_asset_action(&active, &relative, operation);
                                        ui.close_kind(egui::UiKind::Menu);
                                    }
                                }
                                if !uri.is_empty() && ui.button("Copy VFS path").clicked() {
                                    ui.ctx().copy_text(uri.clone());
                                    ui.close_kind(egui::UiKind::Menu);
                                }
                                if ui.button("Copy file path").clicked() {
                                    ui.ctx().copy_text(display_path(&path));
                                    ui.close_kind(egui::UiKind::Menu);
                                }
                            });
                            if response.clicked()
                                && !directory
                                && !scene
                                && self.player.is_none()
                                && let Some((_, root)) =
                                    self.mod_roots.get(self.active_mod).cloned()
                            {
                                let result = self.open_local(&root, &relative);
                                self.report(result);
                            }
                            if response.double_clicked() {
                                if directory {
                                    self.browser_path = relative;
                                } else {
                                    let result = if !relative.starts_with("changes/")
                                        && path.extension().is_some_and(|e| e == "wprefab")
                                    {
                                        self.restore_preview();
                                        self.place_prefab(&uri)
                                    } else if path.extension().is_some_and(|e| e == "wasset") {
                                        self.start_library_import(path.clone(), None, false)
                                    } else if scene {
                                        self.request_scene(&path)
                                    } else {
                                        if relative.starts_with("changes/patch/") {
                                            Ok(())
                                        } else if matches!(
                                            path.extension().and_then(|v| v.to_str()),
                                            Some(
                                                "ts" | "js"
                                                    | "tsx"
                                                    | "jsx"
                                                    | "mts"
                                                    | "cts"
                                                    | "mjs"
                                                    | "cjs"
                                                    | "json"
                                                    | "toml"
                                                    | "wmat"
                                                    | "wgsl"
                                                    | "glsl"
                                                    | "txt"
                                                    | "md"
                                            )
                                        ) {
                                            self.open_script(&path)
                                        } else {
                                            self.status =
                                                format!("Selected {}", display_path(&path));
                                            Ok(())
                                        }
                                    };
                                    self.report(result);
                                }
                            }
                        }
                    });
                });
        });
    }

    pub(super) fn collect_mod_files(
        &mut self,
        root: &Path,
        manifest: &engine::mods::ModManifest,
    ) -> anyhow::Result<()> {
        fn visit(
            root: &Path,
            at: &Path,
            manifest: &engine::mods::ModManifest,
            out: &mut Vec<Resource>,
        ) -> anyhow::Result<()> {
            for entry in std::fs::read_dir(at)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let path = entry.path();
                if kind.is_symlink()
                    || [
                        ".git",
                        ".whatever",
                        "node_modules",
                        "logs",
                        "target",
                        "dist",
                        "types",
                        ".gitkeep",
                        ".gitignore",
                        ".wasset-import.json",
                    ]
                    .contains(&entry.file_name().to_string_lossy().as_ref())
                {
                    continue;
                }
                let relative = path
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                if relative == "changes/original" || relative == "changes/built" {
                    continue;
                }
                let extension = path.extension().and_then(|v| v.to_str()).unwrap_or("");
                out.push(Resource {
                    uri: engine::project::resource_uri(manifest, &relative).unwrap_or_default(),
                    path: path.clone(),
                    scene: extension == "wscene" && !relative.starts_with("changes/"),
                    source: matches!(
                        extension,
                        "ts" | "js" | "tsx" | "jsx" | "mts" | "cts" | "mjs" | "cjs"
                    ),
                    mod_id: manifest.meta.id.clone(),
                    relative,
                    directory: kind.is_dir(),
                });
                if kind.is_dir() {
                    visit(root, &path, manifest, out)?;
                }
            }
            Ok(())
        }
        visit(root, root, manifest, &mut self.resources)
    }
}
fn tile_label(ui: &egui::Ui, rect: egui::Rect, name: &str) {
    let color = ui.visuals().text_color();
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        egui::FontId::proportional(12.0),
        color,
    );
    job.wrap.max_width = 116.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    ui.painter().galley(
        egui::pos2(rect.center().x - galley.size().x * 0.5, rect.top() + 50.0),
        galley,
        color,
    );
}
#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn browser_splitter_resizes_in_the_full_workspace_for_both_tabs() {
        let mut editor = Editor::new(None, None);
        editor.project = Some(Project {
            schema_version: 2,
            game: engine::mods::GameInfo {
                name: "Layout test".into(),
                id: "layout_test".into(),
                ..Default::default()
            },
            mods: vec![],
            build: Default::default(),
            platform: Default::default(),
            path: PathBuf::from("layout-test/whatever.wproject"),
        });
        let ctx = editor.ctx.clone();
        let frame = |editor: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| editor.ui(ctx),
            );
        };
        for tab in [BrowserTab::Assets, BrowserTab::Log] {
            editor.browser_tab = tab;
            frame(&mut editor, vec![]);
            let before = editor.viewport.bottom();
            let start = egui::pos2(600.0, before + 1.0);
            let end = start - egui::vec2(0.0, 100.0);
            frame(&mut editor, vec![egui::Event::PointerMoved(start)]);
            frame(
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                }],
            );
            frame(&mut editor, vec![egui::Event::PointerMoved(end)]);
            frame(
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
            );
            frame(&mut editor, vec![]);
            assert!(
                editor.viewport.bottom() < before - 80.0,
                "browser splitter did not move: {before} -> {}",
                editor.viewport.bottom()
            );
        }
    }
    #[test]
    fn switching_assets_and_empty_or_populated_log_preserves_panel_height() {
        let mut editor = Editor::new(None, None);
        let ctx = editor.ctx.clone();
        let mut sizes = Vec::new();
        for tab in [
            BrowserTab::Assets,
            BrowserTab::Log,
            BrowserTab::Assets,
            BrowserTab::Log,
            BrowserTab::Assets,
        ] {
            editor.browser_tab = tab;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let response = egui::TopBottomPanel::bottom("test_browser")
                        .resizable(true)
                        .default_height(280.0)
                        .min_height(130.0)
                        .show(ctx, |ui| editor.browser_ui(ui));
                    sizes.push(response.response.rect.height());
                    egui::CentralPanel::default().show(ctx, |_| {});
                },
            );
            if tab == BrowserTab::Log {
                editor.logs = vec!["Log line".into(); 40];
            }
        }
        for height in sizes {
            assert!(
                (height - 280.0).abs() < 1.0,
                "panel height changed to {height}"
            );
        }
    }
    #[test]
    fn tile_captions_do_not_advance_wrapped_rows() {
        let ctx = egui::Context::default();
        let mut rects = Vec::new();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 400.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for _ in 0..5 {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(120.0, 75.0),
                                egui::Sense::click_and_drag(),
                            );
                            tile_label(ui, rect, "a long script filename.ts");
                            rects.push(rect);
                        }
                    });
                });
            },
        );
        assert_eq!(rects[0].top(), rects[1].top());
        assert_eq!(rects[1].top(), rects[2].top());
        assert!(rects[3].top() > rects[0].bottom());
        assert_eq!(rects[3].top(), rects[4].top());
    }
}
