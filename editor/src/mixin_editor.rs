//! Pick a real method on the target script before writing a working copy.
use super::*;
use anyhow::Result;
use egui::{Color32, RichText, Ui};
use engine::script::MixinTarget;

struct Choices {
    methods: Vec<MixinTarget>,
    types: bool,
    warning: Option<String>,
}

pub(super) struct Wizard {
    root: PathBuf,
    target: String,
    pending: Option<mpsc::Receiver<Result<Choices>>>,
    choices: Option<Choices>,
    filter: String,
    selected: Option<usize>,
    point: Point,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Point {
    Head,
    Tail,
    Return,
    Wrap,
}
impl Point {
    fn marker(self) -> &'static str {
        match self {
            Self::Head => "HEAD",
            Self::Tail => "TAIL",
            Self::Return => "RETURN",
            Self::Wrap => "Wrap",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Head => "Run before the method body. Edit named arguments through ctx.args.",
            Self::Tail => "Run at the final return or fallthrough. Early returns skip this hook.",
            Self::Return => "Run at every exit. Read or change the result with ctx.returnValue.",
            Self::Wrap => {
                "Control the call. Return ctx.next() to continue or supply your own result."
            }
        }
    }
}

fn signature(method: &MixinTarget) -> String {
    let class = if method.target.is_empty() {
        String::new()
    } else {
        format!("{}.", method.target)
    };
    format!("{class}{}({})", method.method, method.args.join(", "))
}

fn template(target: &str, method: &MixinTarget, point: Point, types: bool) -> Result<String> {
    let class = serde_json::to_string(&method.target)?;
    let name = serde_json::to_string(&method.method)?;
    let wrap = point == Point::Wrap;
    let (imports, context) = if wrap {
        ("Wrap, type WrapContext", "WrapContext")
    } else if point == Point::Head {
        ("Inject, At, type HeadContext", "HeadContext")
    } else {
        ("Inject, At, type MixinContext", "MixinContext")
    };
    let mut source = format!("import {{ Mixin, {imports} }} from \"@whatever-engine/api\";\n\n");
    let mut params = String::new();
    if types && method.typed {
        let path = target.replacen("://", "/", 1);
        let module = path.rsplit_once('.').map_or(&*path, |(m, _)| m);
        let import = serde_json::to_string(&format!("@game/{module}"))?;
        let owner = if method.target.is_empty() {
            source.push_str(&format!(
                "type GameCall = typeof import({import}).{};\n",
                method.method
            ));
            "unknown"
        } else {
            source.push_str(&format!(
                "type Instance = import({import}).{};\ntype GameCall = Instance[{name}];\n",
                method.target
            ));
            "Instance"
        };
        let mut args = Vec::new();
        for (i, key) in method.args.iter().enumerate() {
            args.push(format!(
                "{}: Parameters<GameCall>[{i}]",
                serde_json::to_string(key)?
            ));
        }
        let args = if args.is_empty() {
            "Record<string, never>".into()
        } else {
            format!("{{ {} }}", args.join("; "))
        };
        source.push_str(&format!("type Arguments = {args};\n\n"));
        params = format!("<{owner}, Arguments, ReturnType<GameCall>>");
    }
    let marker = if wrap {
        format!("@Wrap({name})")
    } else {
        format!("@Inject({name}, At.{})", point.marker())
    };
    let next = if wrap { "\n    return ctx.next();" } else { "" };
    Ok(format!(
        "{source}@Mixin({class})\nexport class MyMixin {{\n  {marker}\n  static hook(ctx: {context}{params}) {{\n    // {}{next}\n  }}\n}}\n",
        point.hint()
    ))
}

impl Wizard {
    pub fn new(
        root: PathBuf,
        sdk_root: PathBuf,
        file: studio::Asset,
        registry: engine::mods::ModRegistry,
        source: Vec<u8>,
    ) -> Result<Self> {
        let target = file.target.context("Missing script target")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<Choices> {
                let methods = engine::script::EmbeddedRuntime::bundled()?.mixin_targets(
                    &file.owner,
                    &file.name,
                    String::from_utf8(source)?,
                )?;
                let (types, warning) =
                    match engine::script::bind_target_types(&sdk_root, &registry, &file.owner) {
                        Ok(n) => (n > 0, None),
                        Err(e) => (false, Some(format!("No type hints for this script. {e:#}"))),
                    };
                Ok(Choices {
                    methods,
                    types,
                    warning,
                })
            })();
            let _ = tx.send(result);
        });
        Ok(Self {
            root,
            target,
            pending: Some(rx),
            choices: None,
            filter: String::new(),
            selected: None,
            point: Point::Head,
            error: None,
        })
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.pending else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Script analysis stopped. Please retry."))
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(32));
                return;
            }
        };
        self.pending = None;
        match result {
            Ok(choices) => {
                self.selected = choices.methods.iter().position(|m| m.reason.is_empty());
                self.choices = Some(choices);
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }
    fn choose(&mut self, ui: &mut Ui) {
        let Some(choices) = &self.choices else {
            return;
        };
        if let Some(warning) = &choices.warning {
            ui.colored_label(Color32::LIGHT_YELLOW, warning);
        }
        if choices.methods.is_empty() {
            ui.label("This script has no named functions or class methods with a body. Try a text patch or choose another script.");
            return;
        }
        ui.strong("Target method or function");
        if choices.methods.len() > 6 {
            ui.add(
                studio::input(&mut self.filter)
                    .hint_text("Find a method")
                    .desired_width(f32::INFINITY),
            );
        }
        let q = self.filter.trim().to_lowercase();
        let visible = |m: &MixinTarget| signature(m).to_lowercase().contains(&q);
        if self
            .selected
            .and_then(|i| choices.methods.get(i))
            .is_none_or(|m| !visible(m))
        {
            self.selected = choices
                .methods
                .iter()
                .position(|m| m.reason.is_empty() && visible(m));
        }
        let mut matches = 0;
        egui::ScrollArea::vertical()
            .id_salt("mixin_selectors")
            .auto_shrink([false, true])
            .max_height(154.)
            .show(ui, |ui| {
                for (i, m) in choices.methods.iter().enumerate() {
                    let name = signature(m);
                    if !name.to_lowercase().contains(&q) {
                        continue;
                    }
                    matches += 1;
                    ui.push_id(i, |ui| {
                        let selected = self.selected == Some(i);
                        let response = ui.add_enabled(
                            m.reason.is_empty(),
                            egui::Button::new(RichText::new(&name).monospace())
                                .selected(selected)
                                .frame_when_inactive(selected)
                                .truncate(),
                        );
                        if response
                            .on_hover_text(&name)
                            .on_disabled_hover_text(&m.reason)
                            .clicked()
                        {
                            self.selected = Some(i);
                        }
                    });
                }
            });
        if matches == 0 {
            ui.weak("No methods match this filter.");
            return;
        }
        let Some(method) = self.selected.and_then(|i| choices.methods.get(i)) else {
            ui.label("None of these methods support a hook. Hover a method for details.");
            return;
        };
        ui.separator();
        ui.strong("When to run");
        ui.horizontal_wrapped(|ui| {
            for (point, title) in [
                (Point::Head, "Before"),
                (Point::Tail, "At the end"),
                (Point::Return, "Every return"),
                (Point::Wrap, "Wrap call"),
            ] {
                ui.selectable_value(&mut self.point, point, title);
            }
        });
        ui.label(self.point.hint());
        let decorator = if self.point == Point::Wrap {
            format!("@Wrap({:?})", method.method)
        } else {
            format!("@Inject({:?}, At.{})", method.method, self.point.marker())
        };
        let annotation = format!("@Mixin({:?})\n{decorator}", method.target);
        egui::Frame::new()
            .fill(Color32::from_rgb(19, 22, 27))
            .corner_radius(5)
            .inner_margin(10.)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(source::highlight(&annotation, "ts"));
            });
        ui.colored_label(studio::DIM,"Edit the generated code in its own tab. Use the Guide for additional hooks and selectors.");
    }
    fn save(&self, editor: &mut Editor) -> Result<()> {
        let choices = self
            .choices
            .as_ref()
            .context("Waiting for script analysis")?;
        let method = self
            .selected
            .and_then(|i| choices.methods.get(i))
            .context("Select a method")?;
        let hook = template(&self.target, method, self.point, choices.types)?;
        editor.create_working_copy(&self.root, "mixin", &self.target, hook.as_bytes())?;
        Ok(())
    }
}
impl Editor {
    pub(super) fn mixin_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.studio.mixin.take() else {
            return;
        };
        form.poll(ctx);
        let mut close = false;
        let mut create = false;
        let modal = egui::Modal::new(egui::Id::new("new_mixin"))
            .frame(egui::Frame::window(&ctx.style()))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 72.).clamp(280., 555.));
                ui.spacing_mut().item_spacing.y = 8.;
                ui.heading("Add script mixin");
                ui.add(egui::Label::new(RichText::new(&form.target).color(studio::DIM)).truncate())
                    .on_hover_text(&form.target);
                ui.separator();
                if form.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Reading script signatures and preparing types…");
                    });
                }
                egui::ScrollArea::vertical()
                    .id_salt("new_mixin_body")
                    .max_height((ctx.screen_rect().height() - 225.).clamp(120., 470.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        form.choose(ui);
                        if let Some(error) = &form.error {
                            ui.colored_label(Color32::LIGHT_RED, error);
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    create = ui
                        .add_enabled(form.selected.is_some(), studio::primary("Create mixin"))
                        .clicked();
                    close = ui.button("Cancel").clicked();
                });
            });
        if create {
            match form.save(self) {
                Ok(()) => return,
                Err(e) => form.error = Some(format!("{e:#}")),
            }
        }
        if !close && !modal.should_close() {
            self.studio.mixin = Some(form);
        }
    }
}
