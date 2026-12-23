//! The guide uses the same bundled documentation as the scripting manual.
//! It is a normal, closable tab so a reader can switch back to a game script.
use super::*;
use egui::{Color32, RichText, Ui, vec2};
use studio::{BLUE, DIM};

#[derive(Default, PartialEq, Eq, Copy, Clone, Hash)]
pub(super) enum Topic {
    #[default]
    Start,
    Patches,
    Mixins,
    Sdks,
    Reference,
}
#[derive(Default)]
pub(super) struct Guide {
    pub topic: Topic,
    query: String,
    page: Option<usize>,
}
struct Page {
    depth: usize,
    title: String,
    body: &'static str,
    searchable: String,
}
fn plain(s: &str) -> String {
    let mut s = s.replace('`', "").replace("**", "");
    while let Some(mid) = s.find("](") {
        let Some(start) = s[..mid].rfind('[') else {
            break;
        };
        let Some(end) = s[mid..].find(')') else { break };
        s.replace_range(mid..=mid + end, "");
        s.remove(start);
    }
    s
}
fn pages() -> &'static [Page] {
    static PAGES: std::sync::OnceLock<Vec<Page>> = std::sync::OnceLock::new();
    PAGES.get_or_init(|| {
        let mut pages = vec![];
        for doc in [
            include_str!("../../docs/MODDING.md"),
            include_str!(concat!(env!("OUT_DIR"), "/scripting.md")),
        ] {
            let mut section_start = 0;
            let mut title = String::new();
            let mut depth = 0;
            let mut index = 0;
            let mut in_code = false;
            for line in doc.split_inclusive('\n') {
                if line.starts_with("```") {
                    in_code = !in_code;
                }
                if !in_code
                    && (line.starts_with("## ")
                        || line.starts_with("### ")
                        || line.starts_with("# "))
                {
                    let body = doc[section_start..index].trim();
                    if !title.is_empty() && (depth > 1 || !body.is_empty()) {
                        pages.push(Page {
                            depth,
                            title,
                            body,
                            searchable: body.to_lowercase(),
                        });
                    }
                    depth = line.bytes().take_while(|b| *b == b'#').count();
                    title = plain(line.trim_start_matches('#').trim());
                    section_start = index + line.len();
                }
                index += line.len();
            }
            let body = doc[section_start..].trim();
            if !title.is_empty() && (depth > 1 || !body.is_empty()) {
                pages.push(Page {
                    depth,
                    title,
                    body,
                    searchable: body.to_lowercase(),
                });
            }
        }
        pages
    })
}

#[test]
fn scripting_guide_includes_subsystem_pages_and_shortcut_targets() {
    for title in [
        "Script mixins",
        "Message",
        "Input",
        "Controllers and actions",
        "Graphics",
        "BuiltInComponents.ScreenPanel",
    ] {
        assert!(
            pages().iter().any(|page| page.title == title),
            "missing guide page {title}"
        );
    }
    assert!(
        pages()
            .iter()
            .any(|page| page.searchable.contains("graphics.createcomputepass"))
    );
}

fn code(ui: &mut Ui, text: &str, ext: &str) {
    let lines = text.lines().count();
    let label = match ext {
        "ts" => "TypeScript",
        "js" => "JavaScript",
        "toml" => "TOML",
        "json" => "JSON",
        _ => ext,
    };
    ui.horizontal(|ui| {
        let copied = ui.id().with("example_copied");
        if ui.button("Copy code").clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.data_mut(|d| d.insert_temp(copied, std::time::Instant::now()));
        }
        if ui
            .data(|d| d.get_temp::<std::time::Instant>(copied))
            .is_some_and(|t| t.elapsed().as_secs() < 2)
        {
            ui.colored_label(BLUE, "Copied");
        } else {
            ui.weak(format!(
                "{label}  ·  {lines} {}",
                if lines == 1 { "line" } else { "lines" }
            ));
        }
    });
    egui::Frame::new()
        .fill(Color32::from_rgb(16, 19, 24))
        .inner_margin(12.)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(source::highlight(text, ext))
                            .selectable(true)
                            .extend(),
                    );
                });
        });
}
fn paragraph(ui: &mut Ui, text: &mut String) {
    if !text.is_empty() {
        ui.label(plain(text.trim()));
        text.clear();
    }
}
fn article(ui: &mut Ui, body: &str) {
    let mut text = String::new();
    let mut lang = None;
    for line in body.lines() {
        if let Some(ext) = line.strip_prefix("```") {
            if let Some(language) = lang.take() {
                ui.push_id(ui.next_auto_id(), |ui| code(ui, text.trim_end(), language));
                text.clear();
            } else {
                paragraph(ui, &mut text);
                lang = Some(ext.trim());
            }
        } else if lang.is_some() {
            text.push_str(line);
            text.push('\n');
        } else if line.starts_with('|') {
            paragraph(ui, &mut text);
            let mut fields = line.trim_matches('|').split('|').map(str::trim);
            if let Some(first) = fields
                .next()
                .filter(|f| !f.starts_with('-') && !f.starts_with(":-"))
            {
                ui.colored_label(BLUE, plain(first));
                ui.label(plain(&fields.collect::<Vec<_>>().join("   ")));
            }
        } else if line.trim().is_empty() {
            paragraph(ui, &mut text);
        } else {
            if line.starts_with("- ") || line.chars().nth(1) == Some('.') {
                paragraph(ui, &mut text);
            }
            text.push_str(line.trim());
            text.push(' ');
        }
    }
    paragraph(ui, &mut text);
}
fn step(ui: &mut Ui, heading: &str, body: &str) {
    ui.strong(heading);
    ui.label(RichText::new(body).color(DIM));
    ui.add_space(5.);
}

impl Editor {
    pub(super) fn guide(&mut self, topic: Topic) {
        self.studio.guide.topic = topic;
        self.studio.tabs.guide();
    }
    fn guide_start(&mut self, ui: &mut Ui) {
        let user = self.studio.root.is_some();
        let universal = self.studio.info_universal;
        ui.label(
            RichText::new(if user {
                &self.studio.name
            } else {
                "Modding in Studio"
            })
            .strong()
            .size(24.),
        );
        if universal {
            ui.label("Your universal mod can run in any game. Choose a test game here to try it or use its installed SDKs.");
            ui.add_space(6.);
            step(
                ui,
                "1    Open index.ts in Files",
                "Studio runs this script at startup. Use the API reference above for events, input and messages.",
            );
            step(
                ui,
                "2    Connect to other mods",
                "Use Mod settings to declare dependencies or publish your own TypeScript helpers.",
            );
        } else {
            ui.label(if user {"The game scene is read only. Your changes live in this workspace."}
                else {"Select the destination mod in Files first. You can patch assets from other base mods."});
            ui.add_space(6.);
            step(
                ui,
                "1    Find an asset",
                "Search Game Assets on the right. Click a file to preview it, then choose Modify. You can also right-click the file.",
            );
            step(
                ui,
                "2    Make a working copy",
                "Pick a patch, a replacement or a script mixin. Edit the new tab and press Ctrl+S. Find your working copies in Files.",
            );
        }
        step(
            ui,
            "3    Test your work",
            if user {
                "Check Changes, then use Play or Console → Test server. Type help for server commands. Build mod creates a .wmod to share."
            } else {
                "Check Changes, then use Play or Console → Test server. Build includes the patches in the game."
            },
        );
        ui.horizontal_wrapped(|ui| {
            if !universal && ui.add(studio::primary("Browse game assets")).clicked() {
                self.studio.hide_right = false;
                self.studio.tab = 1;
                ui.ctx()
                    .memory_mut(|m| m.request_focus(egui::Id::new("asset_query")));
            }
            if universal && ui.button("Choose test game…").clicked() {
                let r = self.choose_test_game();
                self.report(r);
            }
            if ui.button("Mod settings").clicked() {
                let r = self.edit_mod();
                self.report(r);
            }
            if ui.button("Explore the API").clicked() {
                self.studio.guide.topic = Topic::Reference;
            }
            if !universal && ui.button("Coinwatch tutorial").clicked() {
                self.studio.guide.show_page("Try the Coinwatch example");
            }
        });
    }
    pub(super) fn guide_ui(&mut self, ui: &mut Ui) {
        let bg = Color32::from_rgb(23, 26, 32);
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0., bg);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(19, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(4., 8.);
                self.studio.guide.navigation(ui);
                let guide = &self.studio.guide;
                let key = (guide.topic, guide.page, guide.query.clone());
                egui::ScrollArea::vertical()
                    .id_salt(("guide_text", key))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 9.;
                        ui.add_space(5.);
                        match self.studio.guide.topic {
                            Topic::Start => self.guide_start(ui),
                            Topic::Reference => self.studio.guide.reference(ui),
                            Topic::Patches => patches(ui),
                            Topic::Mixins => self.studio.guide.mixins(ui),
                            Topic::Sdks => self.guide_sdks(ui),
                        }
                    });
            });
    }

    fn guide_sdks(&mut self, ui: &mut Ui) {
        ui.heading("Share a TypeScript file");
        step(
            ui,
            "Publish an SDK",
            "In Project → Mod settings → Scripts & SDK, choose a .ts file or create a \
             template. Save settings, then edit your exports. The SDK runs in the caller's \
             mod. Use Message for private provider state.",
        );
        step(
            ui,
            "Use a dependency",
            "Put the provider's .wmod in the game's user mods folder. Open Dependencies \
             and select the provider. Save settings and import from @mods/ followed by \
             the provider ID. Your TypeScript editor picks up the types.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Mod settings").clicked() {
                let r = self.edit_mod();
                self.report(r);
            }
            if ui.button("Messaging example").clicked() {
                self.studio.guide.show_page("Publish a mod SDK");
            }
        });
        ui.separator();
        ui.strong("Try the SDK template with two mods");
        ui.label("Use one test game for both. Install Beacon before creating Receiver.");
        ui.horizontal_wrapped(|ui| {
            for title in ["Publish Beacon", "Call Beacon from Receiver"] {
                if ui.button(title).clicked() {
                    self.studio.guide.show_page(title);
                }
            }
        });
    }
}

fn patches(ui: &mut Ui) {
    ui.heading("Choose what should change");
    for (name, help) in [
        (
            "Text patch",
            "For text, scripts or prefabs. Use Find or Edit fields. \
            Changes shows edited lines with nearby context.",
        ),
        (
            "Structural patch",
            "For JSON files, scenes or prefabs. Use Edit fields and \
            choose a property. Browse game assets for paths, then apply the edit. \
            Formatting changes won’t break the patch.",
        ),
        (
            "Binary patch",
            "For textures or other binary files. Use Recolor for a PNG, \
            Use game file to copy another asset, or Open externally and Reload. \
            Build compares the compressed sizes of pixel edits, byte operations and the full file.",
        ),
        (
            "Replace asset",
            "Replace the entire file to override earlier changes. \
            Keep the file format compatible.",
        ),
        (
            "Script mixin",
            "Attach code to a method and keep the original script. \
            See Mixins for selectors and a working example.",
        ),
    ] {
        step(ui, name, help);
    }
}

impl Guide {
    fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (topic, label) in [
                (Topic::Start, "Start here"),
                (Topic::Patches, "Patches"),
                (Topic::Mixins, "Mixins"),
                (Topic::Sdks, "Mod SDKs"),
                (Topic::Reference, "API reference"),
            ] {
                if studio::tab(ui, label, self.topic == topic) {
                    self.topic = topic;
                }
            }
        });
        ui.separator();
        if self.topic != Topic::Reference {
            return;
        }
        ui.horizontal(|ui| {
            if self.page.is_some() && ui.button("Browse topics").clicked() {
                self.page = None;
            }
            let search = studio::input(&mut self.query)
                .hint_text("Search the bundled manual")
                .desired_width((ui.available_width() - 70.).max(60.));
            if ui.add(search).changed() {
                self.page = None;
            }
            if !self.query.is_empty() && ui.button("Clear").clicked() {
                self.query.clear();
                self.page = None;
            }
        });
    }

    fn mixins(&mut self, ui: &mut Ui) {
        ui.heading("Hook into a script");
        ui.label(
            "Preview a script in Game Assets and choose Modify → Add script mixin. \
            Select a method or named function, choose when to run and click Create mixin.",
        );
        ui.label(
            "Use @Inject before or after a method. Use @Wrap to decide whether to \
            continue. An empty @Mixin(\"\") targets a top-level function. Keep the \
            decorators and static handlers in an exported class.",
        );
        code(
            ui,
            r#"import { At, Inject, Mixin, Wrap, type WrapContext }
  from "@whatever-engine/api";

@Mixin("Inventory")
export class InventoryHooks {
  @Inject("start", At.HEAD)
  static setup() { /* Runs before start. */ }

  @Wrap("capacity")
  static capacity(ctx: WrapContext) {
    return ctx.next() * 2;
  }
}"#,
            "ts",
        );
        step(
            ui,
            "Inside the handler",
            "ctx.self is the instance. Use ctx.args for \
            named parameters. Call ctx.next() once to continue or return a new result. \
            Relative imports resolve beside the game script.",
        );
        step(
            ui,
            "Before and after",
            "HEAD runs on entry. TAIL runs at the final return. \
            RETURN covers early exits too. Check changes reports selectors that don't match.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("All mixin selectors").clicked() {
                self.show_page("Script mixins");
            }
            if ui.button("Pulse Lab mixin").clicked() {
                self.show_page("Pulse Lab mixin");
            }
        });
    }

    fn show_page(&mut self, title: &str) {
        self.query.clear();
        self.page = pages().iter().position(|page| page.title == title);
        self.topic = Topic::Reference;
    }
    fn reference(&mut self, ui: &mut Ui) {
        if let Some(page) = self.page.and_then(|id| pages().get(id)) {
            ui.heading(&page.title);
            article(ui, page.body);
            if let Some(id) = self.page {
                let mut links = pages()
                    .iter()
                    .enumerate()
                    .skip(id + 1)
                    .take_while(|(_, p)| p.depth > page.depth)
                    .filter(|(_, p)| p.depth == page.depth + 1)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                let other = match page.title.as_str() {
                    "Controllers and actions" => Some("Input"),
                    "Script mixins" => Some("Working on an asset"),
                    "Working on an asset" => Some("Script mixins"),
                    "Publish a mod SDK" => Some("Message"),
                    "Publish Beacon" => Some("Call Beacon from Receiver"),
                    "Pulse Lab mixin" => Some("Test scripts without a game window"),
                    _ => None,
                };
                if let Some(index) =
                    other.and_then(|name| pages().iter().position(|p| p.title == name))
                {
                    links.push(index);
                }
                if !links.is_empty() {
                    ui.separator();
                    ui.strong("Related topics");
                    for index in links {
                        let text = RichText::new(&pages()[index].title).color(BLUE);
                        if ui.link(text).clicked() {
                            self.page = Some(index);
                        }
                    }
                }
            }
            return;
        }
        let query = self.query.trim().to_lowercase();
        let mut found = 0;
        for in_title in [true, false] {
            for (id, page) in pages().iter().enumerate() {
                if page.title.to_lowercase().contains(&query) != in_title
                    || (!in_title && !page.searchable.contains(&query))
                {
                    continue;
                }
                found += 1;
                if ui
                    .add(egui::Button::new(RichText::new(&page.title).color(BLUE)).frame(false))
                    .clicked()
                {
                    self.page = Some(id);
                }
            }
        }
        if found == 0 {
            ui.weak("No matches. Try Input, Console or Message.");
        }
    }
}
