//! Edit primitives in a validated JSON document, preserving all other bytes.
//! This is especially important when the working file is a contextual patch.
use super::*;
use anyhow::Result;
use egui::{Color32, RichText, Ui, vec2};
use serde_json::Value;
use std::ops::Range;
use studio::{BLUE, DIM};

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    String,
    Number,
    Bool,
    Null,
    Vector,
}
struct Field {
    label: String,
    path: String,
    summary: String,
    kind: Kind,
    spans: Vec<Range<usize>>,
}
struct Index<'a> {
    source: &'a str,
    position: usize,
    fields: Vec<Field>,
}
impl Index<'_> {
    fn peek(&mut self) -> Option<u8> {
        let bytes = self.source.as_bytes();
        while bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.position += 1;
        }
        bytes.get(self.position).copied()
    }
    fn quoted(&mut self) -> Result<Range<usize>> {
        let start = self.position;
        ensure!(self.peek() == Some(b'"'), "Expected a string");
        self.position += 1;
        while let Some(&next) = self.source.as_bytes().get(self.position) {
            self.position += 1;
            match next {
                b'\\' => self.position += 1,
                b'"' => return Ok(start..self.position),
                _ => {}
            }
        }
        anyhow::bail!("Incomplete string")
    }
    // serde_json checked the grammar and recursion depth before this walk.
    // Track offsets in document order, independent of how map keys sort.
    fn walk(&mut self, label: String, path: String) -> Result<()> {
        ensure!(
            self.fields.len() < 30000,
            "Too many fields. Use Find in the text editor."
        );
        let ch = self.peek().context("missing JSON value")?;
        let start = self.position;
        let mut spans = Vec::new();
        let kind = match ch {
            b'{' | b'[' => {
                let object = ch == b'{';
                let end = if object { b'}' } else { b']' };
                let first = self.fields.len();
                let mut n = 0;
                self.position += 1;
                while self.peek() != Some(end) {
                    let key = if object {
                        let span = self.quoted()?;
                        let key = serde_json::from_str::<String>(&self.source[span])?;
                        ensure!(self.peek() == Some(b':'), "missing colon");
                        self.position += 1;
                        key
                    } else {
                        format!("[{n}]")
                    };
                    let parent = if path.is_empty() {
                        label.clone()
                    } else {
                        format!("{path} / {label}")
                    };
                    self.walk(key, parent)?;
                    n += 1;
                    if self.peek() == Some(b',') {
                        self.position += 1;
                    }
                }
                self.position += 1;
                if object
                    || !(2..=4).contains(&n)
                    || self.fields.len() != first + n
                    || !self.fields[first..]
                        .iter()
                        .all(|field| field.kind == Kind::Number && field.path.ends_with(&label))
                {
                    return Ok(());
                }
                spans = self.fields.drain(first..).flat_map(|f| f.spans).collect();
                Kind::Vector
            }
            b'"' => {
                self.quoted()?;
                Kind::String
            }
            _ => {
                while let Some(&b) = self.source.as_bytes().get(self.position) {
                    if b.is_ascii_whitespace() || b",]}".contains(&b) {
                        break;
                    }
                    self.position += 1;
                }
                match ch {
                    b't' | b'f' => Kind::Bool,
                    b'n' => Kind::Null,
                    _ => Kind::Number,
                }
            }
        };
        let summary = if spans.is_empty() {
            spans.push(start..self.position);
            self.source[start..self.position]
                .chars()
                .take(128)
                .collect()
        } else {
            spans
                .iter()
                .map(|r| &self.source[r.clone()])
                .collect::<Vec<_>>()
                .join(", ")
        };
        self.fields.push(Field {
            label,
            path,
            summary,
            kind,
            spans,
        });
        Ok(())
    }
}
pub(super) struct Fields {
    pub id: u64,
    source: String,
    query: String,
    fields: Vec<Field>,
    selection: Option<usize>,
    draft: Vec<String>,
    together: bool,
    picker: Option<asset_picker::Picker>,
    error: Option<String>,
}
impl Fields {
    pub fn changed(&self, text: &str) -> bool {
        self.source != text
    }
    pub fn new(id: u64, text: &str) -> Result<Self> {
        serde_json::from_str::<Value>(text)
            .context("Fix the JSON before editing individual fields")?;
        let mut index = Index {
            source: text,
            position: 0,
            fields: vec![],
        };
        index.walk(String::new(), String::new())?;
        Ok(Self {
            id,
            source: text.to_owned(),
            query: String::new(),
            fields: index.fields,
            selection: None,
            draft: vec![],
            together: false,
            picker: None,
            error: None,
        })
    }
    fn select(&mut self, i: usize) -> Result<()> {
        let field = &self.fields[i];
        self.draft = field
            .spans
            .iter()
            .map(|range| self.source[range.clone()].to_owned())
            .collect();
        if field.kind == Kind::String {
            self.draft[0] = serde_json::from_str(&self.draft[0])?;
        }
        self.together = field.kind == Kind::Vector
            && field.label == "scale"
            && self.draft.iter().all(|val| val == &self.draft[0]);
        self.selection = Some(i);
        self.error = None;
        Ok(())
    }
    fn apply(&self, text: &mut String) -> Result<()> {
        ensure!(
            text == &self.source,
            "This buffer changed. Reopen Edit fields."
        );
        let field = &self.fields[self.selection.context("Choose a field")?];
        let mut next = text.clone();
        for (i, span) in field.spans.iter().enumerate().rev() {
            let raw = &self.draft[if self.together { 0 } else { i }];
            let encoded = if field.kind == Kind::String {
                serde_json::to_string(raw)?
            } else {
                let value = raw.trim();
                let ok = match field.kind {
                    Kind::Number | Kind::Vector => {
                        serde_json::from_str::<serde_json::Number>(value).is_ok()
                    }
                    Kind::Bool => matches!(value, "true" | "false"),
                    _ => serde_json::from_str::<Value>(value).is_ok(),
                };
                ensure!(
                    ok,
                    "Invalid value for {}. Enter a valid JSON {}.",
                    field.label,
                    if matches!(field.kind, Kind::Number | Kind::Vector) {
                        "number"
                    } else {
                        "value"
                    }
                );
                value.to_owned()
            };
            next.replace_range(span.clone(), &encoded);
        }
        serde_json::from_str::<Value>(&next)?;
        *text = next;
        Ok(())
    }
    fn form(&mut self, ui: &mut Ui, text: &mut String, game: Option<&Project>) -> Result<bool> {
        ui.set_width((ui.ctx().screen_rect().width() - 86.).clamp(365., 566.));
        ui.spacing_mut().item_spacing.y = 7.;
        ui.heading("Edit fields");
        ui.label(
            RichText::new("Change a value without reformatting the rest of the file.").color(DIM),
        );
        if ui
            .add(
                studio::input(&mut self.query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Filter by field or value"),
            )
            .changed()
        {
            self.selection = None;
            self.error = None;
        }
        let query = self.query.to_lowercase();
        let visible: Vec<_> = self
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                query.is_empty()
                    || f.label.to_lowercase().contains(&query)
                    || f.path.to_lowercase().contains(&query)
                    || f.summary.to_lowercase().contains(&query)
            })
            .map(|(i, _)| i)
            .collect();
        ui.separator();
        let height = (ui.ctx().screen_rect().height() - 440.).clamp(90., 280.);
        let mut select = None;
        if visible.is_empty() {
            ui.weak("No matching fields. Try a shorter search.");
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("field_rows", &self.query))
                .auto_shrink([false, true])
                .max_height(height)
                .show_rows(ui, 46., visible.len(), |ui, range| {
                    for &index in &visible[range] {
                        let field = &self.fields[index];
                        let (r, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 46.),
                            egui::Sense::click(),
                        );
                        let p = ui.painter();
                        if response.hovered() || self.selection == Some(index) {
                            p.rect_filled(
                                r,
                                5.,
                                if self.selection == Some(index) {
                                    Color32::from_rgb(44, 63, 89)
                                } else {
                                    Color32::from_rgb(45, 50, 59)
                                },
                            );
                        }
                        let line =
                            |x: f32, y: f32, width: f32, text: &str, size: f32, color: Color32| {
                                let mut job = egui::text::LayoutJob::simple_singleline(
                                    text.to_owned(),
                                    egui::FontId::proportional(size),
                                    color,
                                );
                                job.wrap.max_width = width;
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                let galley = ui.fonts(|fonts| fonts.layout_job(job));
                                p.galley(r.min + vec2(x, y), galley, color);
                            };
                        line(9., 3., r.width() * 0.33, &field.label, 14., Color32::WHITE);
                        line(
                            r.width() * 0.38,
                            3.,
                            r.width() * 0.6,
                            &field.summary,
                            14.,
                            BLUE,
                        );
                        line(9., 23., r.width() - 16., &field.path, 12., DIM);
                        if response.on_hover_text(&field.path).clicked() {
                            select = Some(index);
                        }
                    }
                });
        }
        if let Some(i) = select {
            self.select(i)?;
        }
        ui.separator();
        if let Some(index) = self.selection {
            let field = &self.fields[index];
            ui.strong(&field.label);
            ui.push_id(index, |ui| {
                if field.kind == Kind::Vector {
                    ui.checkbox(&mut self.together, "Link axes");
                    ui.horizontal_wrapped(|ui| {
                        for (i, draft) in self.draft.iter_mut().enumerate() {
                            if self.together && i != 0 {
                                break;
                            }
                            ui.label(if self.together {
                                "All axes"
                            } else {
                                ["X", "Y", "Z", "W"][i]
                            });
                            ui.add(studio::input(draft).desired_width(86.));
                        }
                    });
                } else if field.kind == Kind::Bool {
                    ui.horizontal(|ui| {
                        for label in ["true", "false"] {
                            ui.selectable_value(&mut self.draft[0], label.to_string(), label);
                        }
                    });
                } else {
                    ui.add(
                        studio::input(&mut self.draft[0])
                            .desired_width(f32::INFINITY)
                            .hint_text("New value"),
                    );
                    if let Some(game) = game
                        && self.draft[0].contains("://")
                        && let Some((_, ext)) = self.draft[0].rsplit_once('.')
                        && ui.button("Browse game assets").clicked()
                    {
                        match asset_picker::Picker::new(game, ext) {
                            Ok(picker) => self.picker = Some(picker),
                            Err(e) => self.error = Some(format!("{e:#}")),
                        }
                    }
                }
            });
        } else {
            ui.weak("Select a field above to edit its value.");
        }
        if let Some(error) = &self.error {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
        let (apply, cancel) = ui
            .horizontal(|ui| {
                let apply = ui
                    .add_enabled(self.selection.is_some(), studio::primary("Apply edit"))
                    .clicked();
                let cancel = ui.button("Cancel").clicked();
                ui.weak("Save the working copy when done.");
                (apply, cancel)
            })
            .inner;
        if apply {
            self.apply(text)?;
        }
        Ok(apply || cancel)
    }
    pub fn dialog(
        &mut self,
        ctx: &egui::Context,
        text: &mut String,
        game: Option<&Project>,
    ) -> bool {
        if let Some(mut picker) = self.picker.take() {
            match picker.dialog(ctx, true) {
                asset_picker::Picked::Use(file) => self.draft[0] = file.uri,
                asset_picker::Picked::Cancel => {}
                asset_picker::Picked::Wait => self.picker = Some(picker),
            }
            return false;
        }
        let result = egui::Modal::new(egui::Id::new(("edit_fields", self.id)))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| self.form(ui, text, game));
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return true;
        }
        match result.inner {
            Ok(close) => close,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                false
            }
        }
    }
}

#[test]
fn edit_keeps_comments_in_strings_line_endings_and_surrounding_bytes() -> Result<()> {
    let mut source="{\r\n \"δοκιμή\": {\"scale\": [1, 1,\r\n 1], \"name\":\"a\\\"b\"},\"list\":[false, null] }".to_owned();
    let mut fields = Fields::new(1, &source)?;
    fields.select(0)?;
    assert!(fields.together);
    fields.draft[0] = "1.25".into();
    let original = source.clone();
    fields.apply(&mut source)?;
    assert_eq!(
        source,
        original.replace("1, 1,\r\n 1", "1.25, 1.25,\r\n 1.25")
    );
    let mut fields = Fields::new(1, &source)?;
    fields.select(1)?;
    assert_eq!(fields.draft[0], "a\"b");
    fields.draft[0] = "a\nb".into();
    fields.apply(&mut source)?;
    assert!(source.contains(r#""a\nb""#));
    Ok(())
}
