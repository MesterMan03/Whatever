//! Select a mounted resource without extracting the game. The same picker can
//! write a resource URI into a prefab or copy bytes into a working file.
use super::*;
use anyhow::Result;
use egui::{Color32, RichText, Ui, vec2};
use engine::{runtime::RuntimeMode, vfs::VfsPath};
use studio::{BLUE, DIM};

pub(super) struct Selection {
    pub uri: String,
    pub data: Vec<u8>,
    preview: Option<egui::TextureHandle>,
}
pub(super) struct Picker {
    assets: Vec<String>,
    mounts: Vec<LayeredVfs>,
    query: String,
    selected: Option<Selection>,
    error: Option<String>,
}
pub(super) enum Picked {
    Wait,
    Cancel,
    Use(Selection),
}
pub(super) fn texture(ui: &Ui, area: egui::Rect, handle: &egui::TextureHandle) {
    let size = handle.size_vec2();
    let ratio = (area.width() / size.x).min(area.height() / size.y);
    ui.painter().image(
        handle.id(),
        egui::Rect::from_center_size(area.center(), size * ratio),
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
}

impl Picker {
    pub fn new(game: &Project, extension: &str) -> Result<Self> {
        let mut assets = std::collections::BTreeSet::new();
        let mut mounts = Vec::new();
        for mode in [RuntimeMode::Client, RuntimeMode::Server] {
            let (registry, vfs) = game.registry(mode)?;
            for item in registry.iter() {
                for name in registry.content(&item.manifest.meta.id)?.paths(false)? {
                    if !name.starts_with("changes/")
                        && name
                            .rsplit('.')
                            .next()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
                        && let Some(uri) = engine::project::resource_uri(&item.manifest, &name)
                    {
                        assets.insert(uri);
                    }
                }
            }
            mounts.push(vfs);
        }
        Ok(Self {
            assets: assets.into_iter().collect(),
            mounts,
            query: String::new(),
            selected: None,
            error: None,
        })
    }
    fn select(&mut self, ctx: &egui::Context, uri: String) -> Result<()> {
        self.selected = None;
        let key = VfsPath::parse(&uri).context("Invalid game path")?;
        let mount = self
            .mounts
            .iter()
            .find(|m| m.exists(&key))
            .context("Asset not mounted")?;
        let data = mount.read(&key)?;
        ensure!(
            data.len() <= 64 * 1024 * 1024,
            "Asset exceeds the 64 MiB limit"
        );
        let preview = engine::mods::preview_png(&data)
            .ok()
            .map(|img| ctx.load_texture(&uri, img, egui::TextureOptions::NEAREST));
        self.selected = Some(Selection { uri, data, preview });
        Ok(())
    }
    fn ui(&mut self, ui: &mut Ui, reference: bool) -> Picked {
        ui.set_width((ui.ctx().screen_rect().width() - 85.).clamp(380., 602.));
        ui.spacing_mut().item_spacing.y = 7.;
        ui.heading(if reference {
            "Select a game asset"
        } else {
            "Use a game file"
        });
        ui.label(
            RichText::new(if reference {
                "Set this field to a resource from the game."
            } else {
                "Copy a compatible file into this tab. The original game files stay untouched."
            })
            .color(DIM),
        );
        if ui
            .add(
                studio::input(&mut self.query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Filter game files"),
            )
            .changed()
        {
            self.selected = None;
            self.error = None;
        }
        let query = self.query.to_lowercase();
        let visible: Vec<_> = self
            .assets
            .iter()
            .filter(|uri| query.is_empty() || uri.to_lowercase().contains(&query))
            .collect();
        let height = (ui.ctx().screen_rect().height() - 372.).clamp(124., 300.);
        ui.separator();
        let mut choose = None;
        if visible.is_empty() {
            ui.weak("No compatible files match this search.");
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("pick", &query))
                .auto_shrink([false, true])
                .max_height(height)
                .show_rows(ui, 42., visible.len(), |ui, range| {
                    for uri in &visible[range] {
                        let (folder, name) = uri.rsplit_once('/').unwrap_or(("", uri));
                        let (r, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 42.),
                            egui::Sense::click(),
                        );
                        let active = self.selected.as_ref().is_some_and(|s| &s.uri == *uri);
                        if active || response.hovered() {
                            ui.painter().rect_filled(
                                r,
                                5.,
                                if active {
                                    Color32::from_rgb(44, 63, 89)
                                } else {
                                    Color32::from_rgb(45, 50, 59)
                                },
                            );
                        }
                        browser::icon(ui, r.left_center() + vec2(18., 0.), 8., name);
                        let painter = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        painter.text(
                            r.min + vec2(38., 2.),
                            egui::Align2::LEFT_TOP,
                            name,
                            egui::FontId::proportional(14.),
                            Color32::WHITE,
                        );
                        painter.text(
                            r.min + vec2(38., 21.),
                            egui::Align2::LEFT_TOP,
                            folder,
                            egui::FontId::proportional(12.),
                            DIM,
                        );
                        if response.on_hover_text(uri.as_str()).clicked() {
                            choose = Some((*uri).clone());
                        }
                    }
                });
        }
        if let Some(uri) = choose {
            self.error = self.select(ui.ctx(), uri).err().map(|e| format!("{e:#}"));
        }
        ui.separator();
        if let Some(item) = &self.selected {
            ui.horizontal(|ui| {
                if let Some(image) = &item.preview {
                    let (r, _) = ui.allocate_exact_size(vec2(72., 72.), egui::Sense::hover());
                    texture(ui, r, image);
                }
                ui.vertical(|ui| {
                    ui.colored_label(BLUE, &item.uri);
                    let dimensions = item
                        .preview
                        .as_ref()
                        .map(|img| format!("{} × {} px   ·   ", img.size()[0], img.size()[1]))
                        .unwrap_or_default();
                    ui.weak(format!("{dimensions}{} bytes", item.data.len()));
                });
            });
        }
        if let Some(e) = &self.error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.selected.is_some(),
                    studio::primary(if reference { "Use path" } else { "Use file" }),
                )
                .clicked()
                && let Some(selection) = self.selected.take()
            {
                return Picked::Use(selection);
            }
            if ui.button("Cancel").clicked() {
                return Picked::Cancel;
            }
            Picked::Wait
        })
        .inner
    }
    pub fn dialog(&mut self, ctx: &egui::Context, reference: bool) -> Picked {
        let result = egui::Modal::new(egui::Id::new("pick_vfs"))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| self.ui(ui, reference));
        if result.should_close() {
            Picked::Cancel
        } else {
            result.inner
        }
    }
}

pub(super) struct Recolor {
    preview: egui::TextureHandle,
    palette: Vec<[u8; 3]>,
    from: Option<[u8; 3]>,
    hex: String,
    error: Option<String>,
}
fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}
fn parse(input: &str) -> Option<[u8; 3]> {
    let value = input.trim().trim_start_matches('#');
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(value, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}
impl Recolor {
    pub fn new(data: &[u8], preview: &egui::TextureHandle) -> Result<Self> {
        let image = engine::mods::preview_png(data)?;
        let mut counts = std::collections::BTreeMap::new();
        for pixel in image
            .pixels
            .iter()
            .step_by((image.pixels.len() / 32000).max(1))
        {
            if pixel.a() == 255 {
                *counts
                    .entry([pixel.r(), pixel.g(), pixel.b()])
                    .or_insert(0usize) += 1;
            }
        }
        let mut colors: Vec<_> = counts.into_iter().collect();
        colors.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let palette: Vec<_> = colors.into_iter().take(12).map(|p| p.0).collect();
        Ok(Self {
            preview: preview.clone(),
            from: palette.first().copied(),
            palette,
            hex: "#7DB3FF".into(),
            error: None,
        })
    }
    pub fn dialog(&mut self, ctx: &egui::Context, source: &[u8]) -> (bool, Option<Vec<u8>>) {
        let response = egui::Modal::new(egui::Id::new("recolor_png"))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| {
                ui.set_width(460.);
                ui.spacing_mut().item_spacing = vec2(7., 9.);
                ui.heading("Recolor texture");
                ui.label("Choose a color to replace. Pixel transparency is preserved.");
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(112., 112.), egui::Sense::hover());
                    texture(ui, r, &self.preview);
                    ui.vertical(|ui| {
                        ui.selectable_value(&mut self.from, None, "All visible colors");
                        ui.horizontal_wrapped(|ui| {
                            for &rgb in &self.palette {
                                let (r, response) =
                                    ui.allocate_exact_size(vec2(31., 31.), egui::Sense::click());
                                ui.painter().rect_filled(
                                    r.shrink(3.),
                                    4.,
                                    Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                                );
                                if self.from == Some(rgb) {
                                    ui.painter().rect_stroke(
                                        r,
                                        5.,
                                        (1.5, BLUE),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if response.on_hover_text(hex(rgb)).clicked() {
                                    self.from = Some(rgb);
                                }
                            }
                        });
                        if let Some(rgb) = self.from {
                            ui.weak(format!("Replace {}", hex(rgb)));
                        }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong("New color");
                    let mut color = parse(&self.hex).unwrap_or_default();
                    if ui.color_edit_button_srgb(&mut color).changed() {
                        self.hex = hex(color);
                    }
                    ui.add(
                        studio::input(&mut self.hex)
                            .desired_width(112.)
                            .hint_text("#RRGGBB"),
                    );
                });
                if let Some(e) = &self.error {
                    ui.colored_label(Color32::LIGHT_RED, e);
                }
                ui.horizontal(|ui| {
                    if ui.add(studio::primary("Apply color")).clicked() {
                        let result = parse(&self.hex)
                            .context("Enter a color like #66FFCC.")
                            .and_then(|rgb| engine::mods::recolor_png(source, self.from, rgb));
                        match result {
                            Ok(data) => return (true, Some(data)),
                            Err(e) => self.error = Some(format!("{e:#}")),
                        }
                    }
                    (ui.button("Cancel").clicked(), None)
                })
                .inner
            });
        if response.should_close() {
            (true, None)
        } else {
            response.inner
        }
    }
}
