use super::*;

pub(super) use engine::project::Distribution;

fn microsoft_store(ui: &mut egui::Ui, project: &mut Project) -> bool {
    use whatever_project_build::microsoft_store as store;
    let tool = ui.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("store_makepkg"), || {
            store::makepkg()
                .map(|path| display_path(&path))
                .map_err(|e| e.to_string())
        })
        .clone()
    });
    ui.horizontal_wrapped(|ui| {
        ui.strong("Microsoft Store");
        match project
            .next_number(BuildTarget::Windows)
            .and_then(|number| store::package_version(&project.game.version, number))
        {
            Ok(version) => {
                ui.weak(format!("PC package {version}"));
            }
            Err(error) => {
                ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
            }
        }
        if let Ok(path) = &tool {
            ui.label(
                egui::RichText::new("MakePkg detected")
                    .color(egui::Color32::from_rgb(130, 210, 177)),
            )
            .on_hover_text(path);
        }
    });
    if let Err(error) = tool {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    }
    fn field(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) -> bool {
        ui.label(label);
        let response = ui.add(
            egui::TextEdit::singleline(value)
                .min_size(egui::vec2(350., 23.))
                .desired_width(350.)
                .hint_text(hint),
        );
        ui.end_row();
        response.changed()
    }
    let settings = &mut project.platform.microsoft_store;
    let mut changed = false;
    ui.label("Partner Center identity");
    ui.weak("Copy values from Game setup → Identity or leave blank for local testing.");
    egui::Grid::new("store_identity")
        .min_col_width(144.)
        .spacing([12., 8.])
        .show(ui, |ui| {
            for (label, value, hint) in [
                (
                    "Package name",
                    &mut settings.package_name,
                    "Package/Identity/Name",
                ),
                ("Publisher", &mut settings.publisher, "CN=…"),
                (
                    "Publisher name",
                    &mut settings.publisher_display_name,
                    "Publisher display name",
                ),
                ("Store ID", &mut settings.store_id, "12 characters"),
            ] {
                changed |= field(ui, label, value, hint);
            }
        });
    ui.collapsing("Additional identifiers", |ui| {
        egui::Grid::new("store_ids")
            .min_col_width(144.)
            .spacing([12., 8.])
            .show(ui, |ui| {
                for (label, value, hint) in [
                    ("Title ID", &mut settings.title_id, "8 hexadecimal digits"),
                    ("MSA App ID", &mut settings.msa_app_id, "Application ID"),
                    (
                        "Content ID",
                        &mut settings.content_id,
                        "GUID from an existing submission",
                    ),
                ] {
                    changed |= field(ui, label, value, hint);
                }
            });
    });
    if let Err(error) = store::validate_identity(settings) {
        ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
    } else if settings.is_empty() {
        ui.weak(
            "Local test · The Store folder will contain the .msixvc package and validation files.",
        );
    } else {
        ui.weak("MakePkg validates the package locally. Upload it separately in Partner Center.");
    }
    changed
}

// Keep partial input out of the auto-saved project. Both stores use the
// same key, but a game can publish a feature on just one store.
fn store_entries(
    settings: &mut engine::project::PlatformSettings,
    steam: bool,
    boards: bool,
) -> &mut std::collections::BTreeMap<String, String> {
    match (steam, boards) {
        (true, false) => &mut settings.steam.achievements,
        (true, true) => &mut settings.steam.leaderboards,
        (false, false) => &mut settings.apple.achievements,
        (false, true) => &mut settings.apple.leaderboards,
    }
}

fn apple_app(
    ui: &mut egui::Ui,
    project: &mut engine::project::Project,
    target: BuildTarget,
    distribution: Distribution,
) -> bool {
    let settings = &mut project.platform;
    let mut changed = false;
    ui.strong("Apple app");
    ui.weak("The bundle ID is shared by iOS and macOS. Each platform keeps its own build number.");
    let id = ui.make_persistent_id(("apple_app", &project.path));
    let mut identity = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| settings.apple.bundle_id.clone());
    egui::Grid::new(id.with("apps"))
        .min_col_width(144.)
        .show(ui, |ui| {
            ui.label("Bundle ID");
            ui.add(
                egui::TextEdit::singleline(&mut identity)
                    .desired_width(283.)
                    .hint_text("Use automatic ID")
                    .min_size(egui::vec2(283., 22.)),
            );
            ui.end_row();
            if target == BuildTarget::Ios {
                ui.label("Home screen name");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut settings.apple.label)
                            .desired_width(283.)
                            .hint_text(&project.game.name)
                            .min_size(egui::vec2(283., 22.)),
                    )
                    .changed();
                ui.end_row();
            }
        });
    if identity != settings.apple.bundle_id {
        let mut next = settings.clone();
        next.apple.bundle_id.clone_from(&identity);
        if let Err(error) = next.validate() {
            ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
        } else {
            *settings = next;
            changed = true;
        }
    }
    ui.data_mut(|d| d.insert_temp(id, identity));
    if target.concrete() == BuildTarget::Macos {
        if !settings.macos.bundle_id.is_empty() {
            ui.weak("This project has a separate Mac bundle ID. Clear it to use the shared ID.");
            ui.horizontal(|ui| {
                ui.label("Mac bundle ID override");
                let id = ui.make_persistent_id(("mac_bundle", &project.path));
                let mut bundle = ui
                    .data(|d| d.get_temp::<String>(id))
                    .unwrap_or_else(|| settings.macos.bundle_id.clone());
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut bundle)
                            .desired_width(283.)
                            .hint_text("Use shared ID"),
                    )
                    .changed()
                {
                    ui.data_mut(|d| d.insert_temp(id, bundle.clone()));
                }
                let mut next = settings.clone();
                next.macos.bundle_id = bundle;
                if let Err(e) = next.validate() {
                    ui.colored_label(egui::Color32::LIGHT_RED, e.to_string());
                } else if next.macos.bundle_id != settings.macos.bundle_id {
                    *settings = next;
                    changed = true;
                }
            });
        }
        ui.weak("Open Game.xcodeproj on a Mac. Choose your signing team for distribution.");
        if distribution != Distribution::AppStore {
            return changed;
        }
    }
    ui.weak(
        "Game Center and the encryption declaration are shared by iOS and Mac App Store exports.",
    );
    changed |= ui
        .checkbox(&mut settings.apple.game_center, "Enable Game Center")
        .changed();
    ui.collapsing("Apple encryption declaration", |ui| {
            ui.weak("Does the complete app, including third-party libraries, use non-exempt encryption? Review this before submission.");
            for (value, label) in [
                (None, "Leave for App Store Connect"),
                (Some(false), "No, only exempt encryption or none"),
                (Some(true), "Yes, uses non-exempt encryption"),
            ] {
                changed |= ui.radio_value(&mut settings.apple.uses_non_exempt_encryption, value, label).changed();
            }
        });
    if settings.apple.game_center {
        changed |= service_mappings(ui, settings, id, false);
    }
    changed
}

fn steamworks(ui: &mut egui::Ui, project: &mut engine::project::Project) -> bool {
    let settings = &mut project.platform;
    let mut changed = false;
    ui.strong("Steamworks");
    let id = ui.make_persistent_id(("steamworks", &project.path));
    let mut identity = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| {
        settings
            .steam
            .app_id
            .map(|n| n.to_string())
            .unwrap_or_default()
    });
    egui::Grid::new(id.with("apps"))
        .min_col_width(144.)
        .show(ui, |ui| {
            ui.label("Steam App ID");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut identity)
                        .min_size(egui::vec2(155., 22.))
                        .desired_width(155.)
                        .hint_text("Empty disables Steam"),
                );
                if ui.small_button("Use Spacewar (480)").clicked() {
                    identity = "480".into();
                }
            });
            ui.end_row();
        });
    let app_id = (!identity.is_empty()).then(|| identity.parse().unwrap_or_default());
    if app_id != settings.steam.app_id {
        let mut next = settings.clone();
        next.steam.app_id = app_id;
        if let Err(error) = next.validate() {
            ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
        } else {
            *settings = next;
            changed = true;
        }
    }
    ui.data_mut(|d| d.insert_temp(id, identity));
    if settings.steam.app_id == Some(480) {
        ui.colored_label(
            egui::Color32::YELLOW,
            "Spacewar is for testing. Use your own App ID and API names before release.",
        );
    }
    if settings.steam.app_id.is_some() {
        ui.weak("Play uses the active Steam account. Achievements and scores can persist.");
    }
    changed |= service_mappings(ui, settings, id, true);
    changed
}

fn service_mappings(
    ui: &mut egui::Ui,
    settings: &mut engine::project::PlatformSettings,
    id: egui::Id,
    steam: bool,
) -> bool {
    let mut changed = false;
    for (title, boards) in [("Achievements", false), ("Leaderboards", true)] {
        ui.collapsing(title, |ui| {
            let draft = id.with(title);
            let (mut key, mut store_id) = ui
                .data(|d| d.get_temp::<(String, String)>(draft))
                .unwrap_or_default();
            let table = store_entries(settings, steam, boards);
            let mut remove = None;
            for (name, entry) in table.iter() {
                ui.horizontal(|ui| {
                    if ui.small_button("Edit").clicked() {
                        key.clone_from(name);
                        store_id.clone_from(entry);
                    }
                    if ui.small_button("Remove").clicked() {
                        remove = Some(name.clone());
                    }
                    ui.label(name);
                    ui.weak(entry);
                });
            }
            if let Some(name) = remove {
                table.remove(&name);
                changed = true;
            }
            let add = ui
                .horizontal_wrapped(|ui| {
                    for (field, hint) in [
                        (&mut key, "Game key"),
                        (
                            &mut store_id,
                            if steam {
                                "Steam API name"
                            } else {
                                "Game Center ID"
                            },
                        ),
                    ] {
                        ui.add(
                            egui::TextEdit::singleline(field)
                                .hint_text(hint)
                                .desired_width(128.),
                        );
                    }
                    let label = if table.contains_key(&key) {
                        "Update"
                    } else {
                        "Add"
                    };
                    ui.add_enabled(
                        !key.is_empty() && !store_id.is_empty(),
                        egui::Button::new(label),
                    )
                    .clicked()
                })
                .inner;
            let error_id = draft.with("error");
            if add {
                let mut next = settings.clone();
                store_entries(&mut next, steam, boards).insert(key.clone(), store_id.clone());
                if let Err(error) = next.validate() {
                    ui.data_mut(|d| d.insert_temp(error_id, error.to_string()));
                } else {
                    ui.data_mut(|d| d.remove::<String>(error_id));
                    *settings = next;
                    changed = true;
                }
            }
            if let Some(error) = ui.data(|d| d.get_temp::<String>(error_id)) {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
            ui.data_mut(|d| d.insert_temp(draft, (key, store_id)));
        });
    }
    changed
}

fn android_metadata(ui: &mut egui::Ui, project: &mut engine::project::Project) -> bool {
    use engine::project::AndroidSettings;
    let game_id = project.game_id();
    let android = &mut project.platform.android;
    let mut changed = false;
    ui.strong("Android app");
    egui::Grid::new("android_metadata")
        .min_col_width(144.)
        .spacing([12., 12.])
        .show(ui, |ui| {
            for (name, value, default) in [
                (
                    "Package name",
                    &mut android.package_name,
                    AndroidSettings::default_package(&game_id),
                ),
                (
                    "Launcher label",
                    &mut android.label,
                    project.game.name.clone(),
                ),
            ] {
                ui.label(name);
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(value)
                            .hint_text(default)
                            .min_size(egui::vec2(283., 22.))
                            .desired_width(283.),
                    )
                    .changed();
                ui.end_row();
            }
        });
    if let Err(e) = android.package(&game_id) {
        ui.colored_label(egui::Color32::LIGHT_RED, e.to_string());
    }
    ui.weak("Leave fields empty to use the project defaults. Changing the package name creates a separate app. Set the version name and icon in Project.");
    changed
}

impl Editor {
    pub(super) fn theme(&self) {
        let mut style = (*self.ctx.style()).clone();
        #[cfg(windows)]
        if let Ok(bytes) = std::fs::read(
            Path::new(&std::env::var_os("WINDIR").unwrap_or("C:/Windows".into()))
                .join("Fonts/segoeui.ttf"),
        ) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("Studio".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "Studio".into());
            self.ctx.set_fonts(fonts);
        }
        for kind in [egui::TextStyle::Button, egui::TextStyle::Body] {
            style
                .text_styles
                .insert(kind, egui::FontId::proportional(14.));
        }
        let mut visuals = egui::Visuals::dark();
        visuals.override_text_color = Some(egui::Color32::from_rgb(214, 219, 227));
        visuals.panel_fill = egui::Color32::from_rgb(27, 30, 35);
        visuals.window_fill = egui::Color32::from_rgb(34, 37, 44);
        visuals.extreme_bg_color = egui::Color32::from_rgb(18, 21, 25);
        visuals.faint_bg_color = egui::Color32::from_rgb(37, 41, 49);
        visuals.selection.bg_fill = egui::Color32::from_rgb(50, 79, 116);
        visuals.selection.stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(170, 208, 255));
        visuals.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(53, 58, 68));
        visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(43, 48, 57);
        visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(55, 66, 82);
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(7.0, 5.0);
        style.spacing.interact_size.y = 29.0;
        style.spacing.window_margin = egui::Margin::same(18);
        style.spacing.menu_margin = egui::Margin::same(7);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.combo_width = 162.0;
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: false,
            foreground_color: false,
            bar_width: 7.,
            bar_inner_margin: 4.,
            bar_outer_margin: 2.,
            handle_min_length: 26.,
            ..Default::default()
        };
        for state in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            state.corner_radius = egui::CornerRadius::same(5);
            state.weak_bg_fill = state.bg_fill;
        }
        style.spacing.text_edit_width = 180.0;
        style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(73, 82, 96);
        style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(96, 111, 135);
        self.ctx.set_style(style);
    }
    fn common_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers as M};
        if self.input_blocked() || self.flight.active() {
            return;
        }
        let welcome = self.project.is_none() && self.studio.root.is_none();
        if !welcome && ctx.input_mut(|i| i.consume_key(M::SHIFT, Key::F5)) {
            if self.player.is_some() {
                self.stop()
            } else if self.studio.server.is_some() {
                self.request_server_stop()
            }
            return;
        }
        if !welcome && ctx.input_mut(|i| i.consume_key(M::NONE, Key::F5)) {
            let result = self.play();
            self.report(result);
            return;
        }
        if !ctx.wants_keyboard_input()
            && self.studio.preview.is_some()
            && ctx.input_mut(|i| i.consume_key(M::NONE, Key::Escape))
        {
            self.restore_preview();
            return;
        }
        // Clipboard events and text undo belong to the focused text editor.
        let editing = ctx.wants_keyboard_input() || self.studio.tabs.active();
        for action in [
            Action::SaveAs,
            Action::NewScene,
            Action::OpenScene,
            Action::Settings,
            Action::Redo,
            Action::AddEntity,
            Action::NewScript,
            Action::Save,
            Action::NewProject,
            Action::OpenProject,
            Action::Preferences,
            Action::Build,
            Action::Undo,
            Action::Quit,
        ] {
            if welcome
                && !matches!(
                    action,
                    Action::NewProject | Action::OpenProject | Action::Preferences | Action::Quit
                )
            {
                continue;
            }
            if editing && matches!(action, Action::Redo | Action::Undo | Action::AddEntity)
                || self.studio.tabs.active() && action == Action::SaveAs
            {
                continue;
            }
            if let Some(binding) = action.shortcut()
                && ctx.input_mut(|i| {
                    i.consume_shortcut(&binding)
                        || (action == Action::Redo && i.consume_key(M::COMMAND, Key::Y))
                })
            {
                let result = self.action(action);
                self.report(result);
                break;
            }
        }
    }

    pub(super) fn ui(&mut self, ctx: &egui::Context) {
        self.workspace_dialog(ctx);
        self.mixin_dialog(ctx);
        self.studio
            .tabs
            .edit_dialog(ctx, self.studio.target.as_ref().or(self.project.as_ref()));
        self.dialogs(ctx);
        self.preferences_ui(ctx);
        self.mod_editor_ui(ctx);
        self.asset_actions_ui(ctx);
        self.prefabs_ui(ctx);
        if self.input_blocked() {
            ctx.data_mut(|state| {
                state.remove::<hierarchy::DroppedEntity>(egui::Id::new("entity_drop"))
            });
            self.gizmo_drag = None;
            self.viewport_press = None;
            self.hierarchy_press = None;
            self.dragging_entity = None;
            self.dragging_entity = None;
        }
        self.common_shortcuts(ctx);
        let user_mod = self.studio.root.is_some();
        if self.project.is_none() && !user_mod {
            self.viewport = egui::Rect::NOTHING;
            self.welcome_ui(ctx);
            return;
        }
        if !self.studio.tabs.active() && !self.scene_readonly() && !self.flight.active() {
            self.entity_shortcuts(ctx);
        }
        ctx.data_mut(|state| {
            state.remove_temp::<hierarchy::DroppedEntity>(egui::Id::new("entity_drop"))
        });
        self.studio_header(ctx);
        if !self.studio.hide_right {
            egui::SidePanel::right("inspector")
                .resizable(true)
                .default_width(345.0)
                .width_range(290.0..=550.0)
                .show(ctx, |ui| {
                    ui.add_space(7.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(28.0);
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (n, title) in ["Inspector", "Game Assets", "Changes"].iter().enumerate()
                        {
                            if n == 1 && self.studio.info_universal {
                                continue;
                            }
                            if studio::tab(ui, title, self.studio.tab == n as u8) {
                                self.studio.tab = n as u8
                            }
                        }
                    });
                    ui.separator();
                    if self.studio.tab != 0 {
                        self.game_assets_ui(ui);
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("inspector_scroll")
                        .scroll_source(egui::scroll_area::ScrollSource {
                            drag: false,
                            ..Default::default()
                        })
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            if self.scene_readonly() {
                                if user_mod {
                                    self.mod_inspector(ui)
                                } else {
                                    ui.weak("Read-only preview");
                                }
                            } else {
                                self.inspector_ui(ui);
                            }
                        });
                });
        }
        egui::TopBottomPanel::bottom("project_browser")
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .resizable(true)
            .default_height(220.0)
            .min_height(130.0)
            .show(ctx, |ui| self.browser_ui(ui));
        if !self.studio.hide_left {
            egui::SidePanel::left("hierarchy")
                .resizable(true)
                .default_width(260.0)
                .width_range(210.0..=450.0)
                .show(ctx, |ui| {
                    ui.add_space(7.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(28.0);
                        ui.strong("Hierarchy");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.scene_readonly() {
                                if user_mod
                                    && ui.button("↻").on_hover_text("Reload game scene").clicked()
                                {
                                    let r = self.reload_mod_scene();
                                    self.report(r);
                                }
                                return;
                            }
                            ui.menu_button("+", |ui| {
                                for &(label, action) in menus::PRESETS {
                                    if ui.button(label).clicked() {
                                        let result = self.action(action);
                                        self.report(result);
                                        ui.close_kind(egui::UiKind::Menu);
                                    }
                                }
                            });
                        });
                    });
                    ui.separator();
                    self.hierarchy_focused |= ui.rect_contains_pointer(ui.max_rect())
                        && ui.input(|i| i.pointer.primary_pressed());
                    egui::ScrollArea::vertical()
                        .scroll_source(egui::scroll_area::ScrollSource {
                            drag: false,
                            ..Default::default()
                        })
                        .show(ui, |ui| self.hierarchy_ui(ui));
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                if !self.files_ui(ui) {
                    self.viewport_ui(ui);
                }
            });
    }
    pub(super) fn viewport_overlay(&self, ui: &mut egui::Ui) {
        let rect = self.viewport;
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if !self.hide_game_ui {
            engine::presentation::ScreenPanels::prepare(ui.ctx(), &self.world, &self.vfs)
                .draw(&painter, rect);
        }
        let project = |point: Vec3| self.screen_point(point);
        self.draw_cameras(ui);
        self.draw_light_volume(ui);
        if self.document.is_some() {
            let origins = self.origins_visible();
            let selected_id = self
                .document
                .as_ref()
                .filter(|d| !d.selected.is_empty())
                .and_then(|_| self.selected_id());
            let ids = origins
                .then(|| self.world.allocator.alive_entity_ids())
                .into_iter()
                .flatten()
                .chain(selected_id.filter(|_| !origins));
            for id in ids {
                let selected = Some(id) == selected_id;
                if let Some(transform) = self.world.world_transform(&id)
                    && let Some(point) = project(Vec3::from(transform.position))
                {
                    let color = if selected {
                        egui::Color32::from_rgb(255, 184, 95)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(130, 177, 229, 100)
                    };
                    painter.circle_stroke(
                        point,
                        if selected { 7.0 } else { 3.0 },
                        egui::Stroke::new(1.5_f32, color),
                    );
                    if selected && self.tool == viewport::Tool::Select {
                        for (axis, color) in [
                            (Vec3::X, egui::Color32::from_rgb(229, 95, 104)),
                            (Vec3::Y, egui::Color32::from_rgb(113, 211, 135)),
                            (Vec3::Z, egui::Color32::from_rgb(99, 158, 245)),
                        ] {
                            if let Some(end) = project(
                                Vec3::from(transform.position)
                                    + glam::Quat::from_array(transform.rotation) * axis,
                            ) {
                                painter
                                    .line_segment([point, end], egui::Stroke::new(2.0_f32, color));
                            }
                        }
                    }
                }
            }
        }
        painter.text(
            rect.left_bottom() + egui::vec2(16.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            "Drag to orbit   ·   MMB pan   ·   Scroll zoom   ·   F frame",
            egui::FontId::proportional(11.0),
            egui::Color32::from_gray(145),
        );
    }
    fn build_panel(&mut self, ui: &mut egui::Ui, project: &mut Project) -> bool {
        let mut changed = false;
        let previous_vm = project.build.script_vm;
        let previous_target = self.build_target;
        ui.horizontal(|ui| {
            ui.add_sized([144., 29.], egui::Label::new("Platform"))
                .on_hover_text("Remembered locally for this project.");
            egui::ComboBox::from_id_salt("build_target")
                .width(283.)
                .selected_text(previous_target.label())
                .show_ui(ui, |ui| {
                    for target in BuildTarget::ALL.into_iter().filter(|t| t.concrete() == *t) {
                        ui.selectable_value(&mut self.build_target, target, target.label());
                    }
                });
        });
        let target = self.build_target;
        let previous_distribution = self.distribution;
        let options = Distribution::options(target);
        if previous_target != target {
            self.distribution = preferences::load_distribution(project, target);
        }
        if !options.is_empty() {
            ui.horizontal(|ui| {
                ui.add_sized([144., 29.], egui::Label::new("Sub-platform"));
                for &option in options {
                    ui.selectable_value(&mut self.distribution, option, option.label());
                }
            });
        }
        if previous_distribution != self.distribution
            && let Err(e) = preferences::save_distribution(project, target, self.distribution)
        {
            self.status = format!("{e:#}");
        }
        ui.horizontal(|ui| {
            ui.add_sized([144., 29.], egui::Label::new("Next build"));
            match project.next_number(target) {
                Ok(n) => {
                    ui.strong(format!("#{n}"));
                    ui.weak("Advances after a successful export.");
                }
                Err(e) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, e.to_string());
                }
            }
        });
        ui.separator();
        if previous_target != target {
            self.build_kit = None;
            if let Err(error) = preferences::save_build_target(project, target) {
                self.status = format!("Could not remember build target: {error:#}");
            }
        }
        if !matches!(target, BuildTarget::Xbox | BuildTarget::Web) {
            ui.horizontal(|ui| {
                ui.add_sized([144., 29.], egui::Label::new("Player kit"));
                if ui
                    .selectable_label(self.build_kit.is_none(), "Automatic")
                    .clicked()
                {
                    self.build_kit = None;
                }
                if ui.button("Import ZIP…").clicked()
                    && let Some(file) = self
                        .file_dialog("Choose player kit ZIP")
                        .add_filter("Player kit", &["zip"])
                        .pick_file()
                {
                    self.build_kit = Some(file);
                }
                if ui.button("Folder…").clicked()
                    && let Some(dir) = self.file_dialog("Choose player kit folder").pick_folder()
                {
                    self.build_kit = Some(dir);
                }
            });
            if let Some(kit) = &self.build_kit {
                ui.add(egui::Label::new(display_path(kit)).truncate())
                    .on_hover_text(display_path(kit));
            } else if target.is_host() {
                ui.weak("Uses this editor’s desktop player.");
            } else {
                ui.weak(format!(
                    "Build downloads and caches the official v{} player from GitHub.",
                    env!("CARGO_PKG_VERSION")
                ));
            }
        }
        if target == BuildTarget::Android {
            ui.weak("Development APK for ARM64 phones and x64 emulators. Requires Android SDK Build Tools and a JDK.");
            changed |= android_metadata(ui, project);
        }
        if target == BuildTarget::Ios {
            ui.weak("Creates an iPhone project. Open Game.xcodeproj on a Mac to sign and run.");
        }
        if target == BuildTarget::Web {
            ui.weak("Web builds run scripts with full page access. Only export trusted mods. Includes an itch.io ZIP.");
        }
        if target == BuildTarget::Xbox {
            ui.weak("Builds a Developer Mode MSIX and deployable layout. Requires Windows and the Windows SDK.");
        }
        if target.supports_jsc() {
            let native_available = target != BuildTarget::Xbox || cfg!(windows);
            ui.horizontal(|ui| {
                ui.add_sized([144., 29.], egui::Label::new("Script runtime"));
                egui::ComboBox::from_id_salt("script_runtime")
                    .width(283.)
                    .selected_text(previous_vm.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut project.build.script_vm,
                            ScriptVm::Wasm,
                            ScriptVm::Wasm.label(),
                        );
                        ui.add_enabled_ui(native_available, |ui| {
                            ui.selectable_value(
                                &mut project.build.script_vm,
                                ScriptVm::JscTrusted,
                                "JavaScriptCore (trusted mods only)",
                            );
                        })
                        .response
                        .on_disabled_hover_text("Requires a Windows x64 build host.");
                    });
            });
            changed |= previous_vm != project.build.script_vm;
            if project.build.script_vm == ScriptVm::JscTrusted {
                egui::Frame::new().fill(egui::Color32::from_rgb(65,49,31)).corner_radius(6).inner_margin(12.).show(ui,|ui|{ui.colored_label(egui::Color32::from_rgb(255,218,156),"Trusted mods only. Native scripts run without Wasm memory or instruction limits.");});
                if !native_available {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        "Select QuickJS to build on this platform.",
                    );
                } else if previous_vm.check_host().is_err() {
                    ui.weak("Play on this computer uses QuickJS. The exported game uses JavaScriptCore.");
                }
            } else {
                ui.weak("Play and exported games use isolated Wasm instances with memory and instruction limits.");
            }
        }
        if !target.supports_jsc() && target != BuildTarget::Web {
            ui.weak("This build uses QuickJS (Wasm).");
        }
        if (!target.supports_password() || self.distribution == Distribution::AppStore)
            && project.build.encrypt_packs
        {
            ui.colored_label(
                egui::Color32::YELLOW,
                "This platform exports unencrypted game files.",
            );
        }
        if target.supports_password() && self.distribution != Distribution::AppStore {
            changed |= ui
                .checkbox(
                    &mut project.build.encrypt_packs,
                    "Password-protect game packs",
                )
                .changed();
            if project.build.encrypt_packs {
                ui.weak("Build Game will ask for a password. All mod content is packed, including files marked loose. Bootstrap manifests and branding remain public.");
            }
        }
        if matches!(target.concrete(), BuildTarget::Ios | BuildTarget::Macos) {
            ui.separator();
            changed |= apple_app(ui, project, target, self.distribution);
        }
        if self.distribution == Distribution::Steam && target.desktop() {
            ui.separator();
            changed |= steamworks(ui, project);
            self.steam_sdk_picker(ui);
        } else if self.distribution == Distribution::MicrosoftStore {
            ui.separator();
            changed |= microsoft_store(ui, project);
        }
        if target.desktop() && self.distribution != Distribution::AppStore {
            ui.separator();
            ui.collapsing("Discord Rich Presence",|ui|{

                    ui.label("The core mod can set the playing activity in the Discord desktop app.");
                    let discord=&mut project.platform.discord;
                    ui.horizontal(|ui|{
                        ui.label("Application ID");
                        changed |= ui.add(egui::TextEdit::singleline(&mut discord.application_id)
                            .hint_text("Leave empty to disable")
                            .desired_width(270.)).changed();
                    });
                    if let Err(e)=discord.validate() {
                        ui.colored_label(egui::Color32::LIGHT_RED,e.to_string());
                    }
                    ui.weak("Use the public numeric application ID. Never enter a token or secret. Desktop clients only. Changes apply on the next launch.");
                    });
        }

        if target != BuildTarget::Web && !project.build.encrypt_packs {
            changed |= ui.checkbox(&mut project.build.pre_cook, "Include cooked assets")
                .on_hover_text("Ship a ready-to-use cache alongside editable assets. Increases download size and reduces first-launch cooking.")
                .changed();
        } else if project.build.pre_cook {
            ui.weak("Web and encrypted exports omit the disk cache.");
        }
        changed
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.show_settings {
            let mut open = true;
            egui::Modal::new(egui::Id::new("project_settings")).show(ctx,|ui|{ui.set_width(564.0_f32.min(ctx.screen_rect().width()-60.0));
            ui.spacing_mut().item_spacing=egui::vec2(12.,13.);
            ui.horizontal(|ui|{
                ui.heading("Project & build settings");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if ui.button("Close").clicked(){open=false;}});
            });
            ui.horizontal(|ui|{
                ui.selectable_value(&mut self.studio.settings,1,"Project");
                ui.selectable_value(&mut self.studio.settings,0,"Build");
                ui.selectable_value(&mut self.studio.settings,2,"Mods");

            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt(("settings",self.studio.settings)).max_height((ctx.screen_rect().height()-228.0).clamp(155.,590.)).auto_shrink([false,true]).show(ui, |ui| {
            if let Some(mut project)=self.project.clone(){
                let mut changed=false;
                let previous_vm=project.build.script_vm;
                if self.studio.settings==1{
                    egui::Grid::new("branding").min_col_width(138.).spacing([12.,13.]).show(ui,|ui|{
                        ui.spacing_mut().text_edit_width=270.;
                        for (label,value) in [("Game ID",&project.game.id),("Display name",&project.game.name),("Version",&project.game.version),("Company",&project.game.company)]{
                            ui.label(label);ui.label(value);ui.end_row();
                        }
                    });
                    if ui.button("Edit game details in core…").clicked()
                        && let Some((_,root))=self.mod_roots.iter().find(|(id,_)| id=="core") {
                        match self.edit_mod_at(root.clone()) {
                            Ok(())=>open=false,
                            Err(error)=>self.status=format!("{error:#}"),
                        }
                    }
                ui.separator();ui.label("Executable icon");
                ui.horizontal(|ui|{ui.label(project.build.icon.as_deref().and_then(|path|Path::new(path).file_name()).map(|name|name.to_string_lossy().into_owned()).unwrap_or("Whatever icon".into()));
                    if ui.button("Choose…").clicked()&&let Some(path)=self.file_dialog("Choose game icon").add_filter("Game icon",&["png","ico"]).pick_file(){
                        let result=(||->anyhow::Result<String>{let root=project.path.parent().context("project directory")?;let directory=root.join("branding");std::fs::create_dir_all(&directory)?;
                            let extension=path.extension().unwrap_or_default().to_string_lossy();let target=directory.join(format!("game-icon.{extension}"));
                            if path.canonicalize()?!=target.canonicalize().unwrap_or(target.clone()){std::fs::copy(&path,&target)?;}
                            Ok(format!("branding/game-icon.{extension}"))})();match result{Ok(path)=>{project.build.icon=Some(path);changed=true;},Err(error)=>self.status=format!("{error:#}")}
                    }
                    if project.build.icon.is_some()&&ui.button("Reset").clicked(){project.build.icon=None;changed=true;}
                });
                ui.weak("PNG or ICO. Build embeds multiple icon sizes and game metadata into the launcher.");
                }
                if self.studio.settings==0{
                    changed |= self.build_panel(ui,&mut project);
                }else if self.studio.settings==2{ui.strong("Exclude from build");
                for (id,_) in &self.mod_roots {
                    if id=="core" {continue;}
                    let mut excluded=project.build.exclude_mods.contains(id);
                    let required_by=self.mod_dependencies.iter().filter(|(owner,deps)|!project.build.exclude_mods.contains(owner)&&deps.contains(id)).map(|(owner,_)|owner.as_str()).collect::<Vec<_>>();
                    let response=ui.horizontal(|ui| {
                        let response=ui.add_enabled(excluded||required_by.is_empty(),egui::Checkbox::new(&mut excluded,id));
                        if required_by.is_empty() {
                            response
                        } else {
                            ui.weak(format!("Required by: {}", required_by.join(", ")));
                            let reason=format!("Required by: {}. Exclude the dependent mods first.",required_by.join(", "));
                            response.on_hover_text(&reason).on_disabled_hover_text(reason)
                        }
                    }).inner;
                    if response.changed(){
                        let previous=project.build.exclude_mods.clone();project.build.exclude_mods.retain(|item|item!=id);if excluded{project.build.exclude_mods.push(id.clone());}
                        match project.validate_build_selection(){Ok(())=>changed=true,Err(error)=>{project.build.exclude_mods=previous;self.status=format!("{error:#}");}}
                    }
                }
                if let Err(error)=project.validate_build_selection(){ui.colored_label(egui::Color32::LIGHT_RED,format!("{error:#}"));}
                ui.weak("Player and mod runtime are included automatically.");}
                if self.studio.settings == 0 {
                    ui.separator();
                    ui.strong("Output folder");
                    ui.horizontal(|ui| {
                        if ui.button("Browse…").clicked() {
                            self.choose_build_destination(&project);
                        }
                        let path = self.build_destination(&project).map(display_path)
                            .unwrap_or_else(|| "Choose a destination on first Build".into());
                        ui.add(egui::Label::new(&path).truncate()).on_hover_text(&path);
                    });
                    ui.weak("Choose an empty folder or a previous Whatever build. Studio remembers it for this target.");
                }
                if changed{match project.save(){Ok(())=>{
                    if previous_vm != project.build.script_vm {
                        self.jsc_play_trusted = project.build.script_vm == ScriptVm::JscTrusted;
                    }
                    if let Some(window)=&self.window{window.set_title(&format!("{} — Whatever Editor",project.game.name));}self.project=Some(project);},Err(error)=>self.status=format!("{error:#}")}}
            }
            });
            ui.separator();
            ui.horizontal(|ui|{ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                if ui.add_enabled(self.job.is_none(),studio::primary("Build game")).clicked(){let result=self.action(Action::Build);self.report(result);}
            });});
        });
            self.show_settings = open && !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        }
        if self.show_new_project || self.show_new_mod {
            let is_project = self.show_new_project;
            let mut open = true;
            let mut create = false;
            egui::Modal::new(egui::Id::new("create_project_mod")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.horizontal(|ui| {
                    ui.heading(if is_project {
                        "New Project"
                    } else {
                        "Create Mod"
                    });
                    if ui.button("Cancel").clicked() {
                        open = false;
                    }
                });
                ui.label("Name");
                ui.text_edit_singleline(&mut self.draft_name);
                ui.label(if is_project { "Game ID" } else { "Mod ID" });
                ui.text_edit_singleline(&mut self.draft_id);
                if is_project {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                self.draft_directory
                                    .as_ref()
                                    .map(|path| display_path(path))
                                    .unwrap_or("Choose a parent directory".into()),
                            )
                            .truncate(),
                        );
                        if ui.button("Browse…").clicked() {
                            self.draft_directory = self
                                .file_dialog("Choose project parent directory")
                                .pick_folder();
                        }
                    });
                }
                ui.add_space(10.0);
                create = ui
                    .add_enabled(
                        !is_project || self.draft_directory.is_some(),
                        egui::Button::new(if is_project {
                            "Create Project"
                        } else {
                            "Create Mod"
                        }),
                    )
                    .clicked();
            });
            if create {
                let result = (|| -> anyhow::Result<()> {
                    ensure!(
                        engine::sandbox::valid_storage_id(&self.draft_id),
                        "use a lowercase ID containing letters, digits, underscores or hyphens"
                    );
                    if is_project {
                        if !self.confirm_leave()? {
                            return Ok(());
                        }
                        let directory = self
                            .draft_directory
                            .as_ref()
                            .context("project parent directory")?
                            .join(&self.draft_id);
                        let project = engine::project::create_project(
                            &directory,
                            &self.draft_id,
                            &self.draft_name,
                            &engine::project::default_core()?,
                        )?;
                        self.set_project(project)?;
                    } else {
                        self.save_if_dirty()?;
                        let mut project = self.project.clone().context("open a project")?;
                        let root = project
                            .path
                            .parent()
                            .context("project directory")?
                            .join("mods")
                            .join(&self.draft_id);
                        engine::project::create_mod(
                            &root,
                            &engine::project::ModOptions::new(&self.draft_id, &self.draft_name),
                        )?;
                        project.add_mod(&root)?;
                        self.set_project(project)?;
                        self.open_scene(&root.join("scenes/main.wscene"))?;
                    }
                    open = false;
                    Ok(())
                })();
                self.report(result);
            }
            self.show_new_project = is_project && open;
            self.show_new_mod = !is_project && open;
        }
    }
}
