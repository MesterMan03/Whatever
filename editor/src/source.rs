//! Lightweight source rendering shared by game asset previews and working files.
use egui::{Color32 as Color, FontId, TextFormat, Ui, pos2, text::LayoutJob, vec2};

const INK: Color = Color::from_rgb(209, 218, 234);
const MUTED: Color = Color::from_rgb(120, 139, 165);
const KEY: Color = Color::from_rgb(196, 154, 255);
const STRING: Color = Color::from_rgb(167, 213, 141);
const TYPE: Color = Color::from_rgb(103, 213, 199);
const CALL: Color = Color::from_rgb(130, 185, 255);
const NUMBER: Color = Color::from_rgb(249, 189, 121);
const LINE: f32 = 21.;
const PLUS: Color = Color::from_rgb(112, 221, 165);
const MINUS: Color = Color::from_rgb(249, 142, 149);

pub(super) fn highlight(text: &str, ext: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut rest = text;
    let config = matches!(ext, "toml" | "wproject");
    let plain = matches!(ext, "md" | "txt" | "csv");
    while let Some(c) = rest.chars().next() {
        let (n, color) = if plain {
            (rest.len(), INK)
        } else if rest.starts_with("//") || config && c == '#' {
            (rest.find('\n').unwrap_or(rest.len()), MUTED)
        } else if let Some(after) = rest.strip_prefix("/*") {
            (after.find("*/").map_or(rest.len(), |i| i + 4), MUTED)
        } else if matches!(c, '"' | '\'' | '`') {
            let mut escaped = false;
            let mut n = 1;
            for ch in rest[1..].chars() {
                n += ch.len_utf8();
                if !escaped && (ch == c || ch == '\n' && c != '`') {
                    break;
                }
                escaped = ch == '\\' && !escaped;
            }
            (
                n,
                if rest[n..].trim_start().starts_with(':') {
                    CALL
                } else {
                    STRING
                },
            )
        } else if c.is_ascii_digit() {
            (
                rest.find(|v: char| !v.is_ascii_alphanumeric() && !matches!(v, '.' | '_'))
                    .unwrap_or(rest.len()),
                NUMBER,
            )
        } else if c.is_alphabetic() || matches!(c, '_' | '$' | '@') {
            let n = rest
                .find(|v: char| !(v.is_alphanumeric() || matches!(v, '_' | '$' | '@')))
                .unwrap_or(rest.len());
            let color = match &rest[..n] {
                "import" | "from" | "export" | "as" | "class" | "extends" | "implements"
                | "interface" | "type" | "enum" | "const" | "let" | "var" | "function"
                | "async" | "await" | "return" | "if" | "else" | "for" | "while" | "switch"
                | "case" | "break" | "continue" | "new" | "this" | "super" | "override"
                | "public" | "private" | "protected" | "readonly" | "static" | "default" | "in"
                | "of" | "throw" | "try" | "catch" | "finally" | "typeof" | "instanceof"
                | "abstract" | "fn" | "struct" => KEY,
                "null" | "true" | "false" | "undefined" => NUMBER,
                "void" | "number" | "string" | "boolean" | "any" | "unknown" => TYPE,
                _ if c == '@' => NUMBER,
                _ if c.is_uppercase() => TYPE,
                _ if rest[n..].trim_start().starts_with('(') || config => CALL,
                _ => INK,
            };
            (n, color)
        } else {
            (c.len_utf8(), INK)
        };
        if let Some(prev) = job.sections.last_mut().filter(|s| s.format.color == color) {
            job.text.push_str(&rest[..n]);
            prev.byte_range.end += n;
        } else {
            job.append(
                &rest[..n],
                0.,
                TextFormat {
                    color,
                    font_id: FontId::monospace(14.),
                    line_height: Some(LINE),
                    ..Default::default()
                },
            );
        }
        rest = &rest[n..];
    }
    job
}

#[derive(Default)]
struct Highlighter;
impl egui::cache::ComputerMut<(&str, &str), LayoutJob> for Highlighter {
    fn compute(&mut self, (text, ext): (&str, &str)) -> LayoutJob {
        highlight(text, ext)
    }
}

fn scroll() -> egui::ScrollArea {
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: false,
            ..Default::default()
        })
}

#[derive(Default)]
pub(super) struct Find {
    open: bool,
    focus: bool,
    needle: String,
    substitution: String,
    current: usize,
    jump: bool,
    replace: bool,
}
impl Find {
    pub fn open(&mut self, replace: bool) {
        self.open = true;
        self.focus = true;
        self.jump = true;
        self.replace |= replace;
    }
    fn matches(&self, text: &str) -> usize {
        if self.needle.is_empty() {
            0
        } else {
            text.matches(&self.needle).count()
        }
    }
    fn selected(&self, text: &str) -> Option<std::ops::Range<usize>> {
        if !self.open || self.needle.is_empty() {
            return None;
        }
        let (start, _) = text.match_indices(&self.needle).nth(self.current)?;
        Some(start..start + self.needle.len())
    }
    fn bar(&mut self, ui: &mut Ui, text: &mut String, editable: bool) -> bool {
        if !self.open {
            return false;
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.open = false;
            return false;
        }
        let mut changed = false;
        egui::Frame::new()
            .fill(Color::from_rgb(34, 39, 47))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(6., 5.);
                ui.horizontal_wrapped(|ui| {
                    let query = ui.add(
                        super::studio::input(&mut self.needle)
                            .desired_width(168.)
                            .hint_text("Find in file"),
                    );
                    if std::mem::take(&mut self.focus) {
                        query.request_focus();
                    }
                    if query.changed() {
                        self.current = 0;
                        self.jump = true;
                    }
                    let count = self.matches(text);
                    if self.current >= count {
                        self.current = 0;
                    }
                    if !self.needle.is_empty() {
                        ui.colored_label(
                            if count > 0 { INK } else { MINUS },
                            if count == 0 {
                                "No matches".to_owned()
                            } else {
                                format!("{} of {count}", self.current + 1)
                            },
                        );
                    }
                    let enter =
                        query.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let prev = enter && ui.input(|input| input.modifiers.shift);
                    if enter {
                        query.request_focus();
                    }
                    if ui
                        .add_enabled(count > 0, egui::Button::new("Previous"))
                        .clicked()
                        || prev && count > 0
                    {
                        self.current = (self.current + count - 1) % count;
                        self.jump = true;
                    }
                    if ui
                        .add_enabled(count > 0, egui::Button::new("Next"))
                        .clicked()
                        || enter && !prev && count > 0
                    {
                        self.current = (self.current + 1) % count;
                        self.jump = true;
                    }
                    if editable {
                        ui.toggle_value(&mut self.replace, "Replace");
                    }
                    if ui.button("Close").clicked() {
                        self.open = false;
                    }
                });
                if self.replace && editable {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            super::studio::input(&mut self.substitution)
                                .hint_text("Replace with")
                                .desired_width(168.),
                        );
                        let count = self.matches(text);
                        let extra = self.substitution.len().saturating_sub(self.needle.len());
                        let can_replace = count > 0 && text.len() + extra <= 1024 * 1024;
                        if ui
                            .add_enabled(can_replace, egui::Button::new("Replace one"))
                            .clicked()
                            && let Some(range) = self.selected(text)
                        {
                            text.replace_range(range, &self.substitution);
                            if self.current >= self.matches(text) {
                                self.current = 0;
                            }
                            changed = true;
                            self.jump = true;
                        }
                        if ui
                            .add_enabled(
                                can_replace
                                    && text.len() + extra.saturating_mul(count) <= 1024 * 1024,
                                egui::Button::new(format!("Replace all ({count})")),
                            )
                            .clicked()
                        {
                            *text = text.replace(&self.needle, &self.substitution);
                            self.current = 0;
                            changed = true;
                            self.jump = true;
                        }
                    });
                }
            });
        changed
    }
}

pub(super) fn code(
    ui: &mut Ui,
    id: egui::Id,
    ext: &str,
    text: &mut String,
    editable: bool,
    find: &mut Find,
) -> bool {
    let replaced = find.bar(ui, text, editable);
    let mut slice;
    let buffer: &mut dyn egui::TextBuffer = if editable {
        text
    } else {
        slice = text.as_str();
        &mut slice
    };
    scroll()
        .show(ui, |ui| {
            let mut layout = |ui: &Ui, buf: &dyn egui::TextBuffer, _: f32| {
                let job = ui.ctx().memory_mut(|mem| {
                    mem.caches
                        .cache::<egui::cache::FrameCache<LayoutJob, Highlighter>>()
                        .get((buf.as_str(), ext))
                });
                ui.fonts(|fonts| fonts.layout_job(job))
            };
            let output = egui::TextEdit::multiline(buffer)
                .id(id)
                .code_editor()
                .font(FontId::monospace(14.))
                .frame(false)
                .margin(egui::Margin {
                    left: 66,
                    right: 14,
                    top: 10,
                    bottom: 12,
                })
                .desired_width(f32::INFINITY)
                .desired_rows(1)
                .layouter(&mut layout)
                .show(ui);
            if let Some(range) = find.selected(buffer.as_str()) {
                let a = buffer.as_str()[..range.start].chars().count();
                let b = a + find.needle.chars().count();
                let point = |i| {
                    output
                        .galley
                        .pos_from_cursor(egui::text::CCursor::new(i))
                        .translate(output.galley_pos.to_vec2())
                };
                let rect = point(a).union(point(b)).expand(1.);
                ui.painter()
                    .rect_filled(rect, 2., Color::from_rgba_unmultiplied(255, 189, 76, 58));
                if std::mem::take(&mut find.jump) {
                    ui.scroll_to_rect(rect.expand(16.), None);
                }
            }
            let x = output.galley_pos.x - 22.;
            let clip = ui.clip_rect();
            let p = ui.painter();
            p.vline(x + 8., clip.y_range(), (1., Color::from_rgb(44, 50, 59)));
            for (i, row) in output.galley.rows.iter().enumerate() {
                let y = output.galley_pos.y + row.rect().center().y;
                if y > clip.bottom() + LINE {
                    break;
                }
                if y >= clip.top() - LINE {
                    p.text(
                        pos2(x, y),
                        egui::Align2::RIGHT_CENTER,
                        i + 1,
                        FontId::monospace(12.),
                        MUTED,
                    );
                }
            }
            replaced || output.response.changed()
        })
        .inner
}

#[derive(Default)]
pub(super) struct Changes {
    rows: Vec<(Option<usize>, Option<usize>, String)>,
    pub added: usize,
    pub removed: usize,
}

impl Changes {
    pub fn between(original: &str, working: &str) -> Self {
        let old: Vec<_> = original.split_inclusive('\n').collect();
        let new: Vec<_> = working.split_inclusive('\n').collect();
        let mut diff = Self::default();
        let mut end = 0;
        for (a, b) in whatever_engine::mods::changed_lines(&old, &new) {
            let start = if end > 0 && a.start <= end + 6 {
                end
            } else {
                a.start.saturating_sub(3).max(end)
            };
            if end > 0 && start > end {
                for (i, line) in old.iter().enumerate().skip(end).take(3) {
                    diff.rows.push((
                        Some(i + 1),
                        Some(i + 1 + diff.added - diff.removed),
                        line.trim_end_matches(['\r', '\n']).into(),
                    ));
                }
                end += 3;
            }
            if start > end {
                diff.rows
                    .push((None, None, format!("{} unchanged lines", start - end)));
            }
            for (i, line) in old.iter().enumerate().take(a.start).skip(start) {
                diff.rows.push((
                    Some(i + 1),
                    Some(b.start + 1 - (a.start - i)),
                    line.trim_end_matches(['\r', '\n']).into(),
                ));
            }
            diff.removed += a.len();
            diff.added += b.len();
            end = a.end;
            for i in a {
                diff.rows.push((
                    Some(i + 1),
                    None,
                    old[i].trim_end_matches(['\r', '\n']).into(),
                ));
            }
            for i in b {
                diff.rows.push((
                    None,
                    Some(i + 1),
                    new[i].trim_end_matches(['\r', '\n']).into(),
                ));
            }
        }
        if end < old.len() && !diff.rows.is_empty() {
            let last = (end + 3).min(old.len());
            for (i, line) in old.iter().enumerate().take(last).skip(end) {
                diff.rows.push((
                    Some(i + 1),
                    Some(i + 1 + diff.added - diff.removed),
                    line.trim_end_matches(['\r', '\n']).into(),
                ));
            }
            if last < old.len() {
                diff.rows
                    .push((None, None, format!("{} unchanged lines", old.len() - last)));
            }
        }
        diff
    }
    pub fn ui(&self, ui: &mut Ui, ext: &str) {
        if self.rows.is_empty() {
            ui.add_space(16.);
            ui.vertical_centered(|ui| ui.weak("No changes from the original."));
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        scroll().show_rows(ui, 24., self.rows.len(), |ui, rows| {
            for i in rows {
                let (old, new, text) = &self.rows[i];
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 24.), egui::Sense::hover());
                let (sign, color, bg) = match (old, new) {
                    (None, None) => ("···", MUTED, Color::from_rgb(32, 39, 50)),
                    (None, _) => ("+", PLUS, Color::from_rgb(23, 54, 46)),
                    (_, None) => ("−", MINUS, Color::from_rgb(63, 35, 43)),
                    _ => ("", MUTED, Color::TRANSPARENT),
                };
                let p = ui.painter();
                p.rect_filled(r, 0., bg);
                for (n, x) in [(old, 43.), (new, 90.)] {
                    if let Some(n) = n {
                        p.text(
                            r.left_center() + vec2(x, 0.),
                            egui::Align2::RIGHT_CENTER,
                            n,
                            FontId::monospace(12.),
                            color,
                        );
                    }
                }
                p.text(
                    r.left_center() + vec2(111., 0.),
                    egui::Align2::CENTER_CENTER,
                    sign,
                    FontId::monospace(14.),
                    color,
                );
                let mut job = highlight(text, ext);
                if old.is_none() && new.is_none() {
                    for s in &mut job.sections {
                        s.format.color = MUTED;
                    }
                }
                let galley = ui.fonts(|f| f.layout_job(job));
                let width = galley.size().x + 152.;
                p.galley(r.left_center() + vec2(132., -LINE / 2.), galley, INK);
                ui.set_min_width(width);
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_source_and_handles_unicode_and_escapes() {
        let s = "/* hi */\nconst café = \"🍵\\\"\"; // hello\n@Mixin('test')";
        let job = highlight(s, "ts");
        assert_eq!(job.text, s);
        assert!(job.sections.len() > 5);
    }
    #[test]
    fn changes_number_both_sides_after_insertions_and_deletions() {
        let diff = Changes::between("a\nb\nc\nd\ne\n", "a\nx\ny\nb\nc\ne\n");
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(diff.rows[3], (Some(2), Some(4), "b".into()));
        assert_eq!(diff.rows[5], (Some(4), None, "d".into()));
        assert_eq!(diff.rows[6], (Some(5), Some(6), "e".into()));
    }
}
