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

fn highlight(text: &str, ext: &str) -> LayoutJob {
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

pub(super) fn code(ui: &mut Ui, id: egui::Id, ext: &str, text: &mut dyn egui::TextBuffer) -> bool {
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
            let output = egui::TextEdit::multiline(text)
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
            output.response.changed()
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
                for i in end..end + 3 {
                    diff.rows.push((
                        Some(i + 1),
                        Some(i + 1 + diff.added - diff.removed),
                        old[i].trim_end_matches(['\r', '\n']).into(),
                    ));
                }
                end += 3;
            }
            if start > end {
                diff.rows
                    .push((None, None, format!("{} unchanged lines", start - end)));
            }
            for i in start..a.start {
                diff.rows.push((
                    Some(i + 1),
                    Some(b.start + 1 - (a.start - i)),
                    old[i].trim_end_matches(['\r', '\n']).into(),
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
            for i in end..last {
                diff.rows.push((
                    Some(i + 1),
                    Some(i + 1 + diff.added - diff.removed),
                    old[i].trim_end_matches(['\r', '\n']).into(),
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
