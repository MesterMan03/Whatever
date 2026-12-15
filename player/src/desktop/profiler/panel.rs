use super::{Mode, Page, Profiler};
use egui::{
    Align2, Color32, Context, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use whatever_engine::profiler::{Distribution, Frame};

pub(super) const BG: Color32 = Color32::from_rgb(15, 18, 26);
pub(super) const PANEL: Color32 = Color32::from_rgb(25, 29, 40);
pub(super) const RULE: Color32 = Color32::from_rgb(46, 53, 70);
pub(super) const TEXT: Color32 = Color32::from_rgb(239, 243, 252);
pub(super) const SUB: Color32 = Color32::from_rgb(159, 174, 197);
pub(super) const CPU: Color32 = Color32::from_rgb(78, 222, 199);
pub(super) const GPU: Color32 = Color32::from_rgb(188, 156, 255);
pub(super) const SIM: Color32 = Color32::from_rgb(255, 185, 108);
pub(super) const WARN: Color32 = Color32::from_rgb(255, 122, 128);
const SERIES: [Color32; 4] = [TEXT, CPU, GPU, SIM];
const LABELS: [&str; 4] = ["Frame", "Render CPU", "GPU", "Simulation"];

fn text(ui: &Ui, at: Pos2, anchor: Align2, s: impl ToString, sz: f32, color: Color32) {
    ui.painter()
        .text(at, anchor, s.to_string(), FontId::proportional(sz), color);
}
fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG)
        .corner_radius(10)
        .stroke(Stroke::new(1_f32, RULE))
        .inner_margin(14)
}
fn style(ui: &mut Ui) {
    let v = ui.visuals_mut();
    v.override_text_color = Some(TEXT);
    v.extreme_bg_color = PANEL;
    v.widgets.inactive.bg_fill = RULE;
    v.widgets.inactive.weak_bg_fill = RULE;
    v.widgets.hovered.bg_fill = Color32::from_rgb(51, 64, 86);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(51, 64, 86);
    v.widgets.active.bg_fill = Color32::from_rgb(46, 88, 96);
    v.selection.bg_fill = Color32::from_rgb(43, 74, 85);
    v.selection.stroke = Stroke::new(1_f32, CPU);
    ui.spacing_mut().item_spacing = vec2(7., 6.);
    ui.spacing_mut().button_padding = vec2(9., 5.);
}

fn rate(ms: f64) -> f64 {
    if ms > 0. { 1000. / ms } else { 0. }
}
fn value(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |x| format!("{x:.2}"))
}
fn median(d: &Distribution) -> String {
    value((d.count > 0).then_some(d.p50))
}
fn tail(d: &Distribution) -> String {
    if d.count == 0 {
        "No sample".into()
    } else {
        format!("P95 {:.2}   P99 {:.2}", d.p95, d.p99)
    }
}

impl Profiler {
    pub(super) fn hud(&mut self, ctx: &Context) {
        egui::Area::new(egui::Id::new("performance_hud"))
            .interactable(false)
            .anchor(Align2::RIGHT_TOP, vec2(-12., 12.))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                frame().show(ui, |ui| {
                    style(ui);
                    ui.set_width(304.);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:.0} FPS", rate(self.stats.frames.mean)))
                                .strong()
                                .size(19.),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{:.2} ms   P95 {:.2}",
                                self.stats.frames.mean, self.stats.frames.p95
                            ))
                            .color(SUB),
                        );
                    });
                    self.plot(ui, 64., false);
                    ui.horizontal(|ui| {
                        for (n, t, c) in [
                            ("CPU", &self.stats.cpu, CPU),
                            ("GPU", &self.stats.gpu, GPU),
                            ("Tick", &self.stats.ticks, SIM),
                        ] {
                            ui.label(
                                RichText::new(format!("{n} {}", median(t)))
                                    .size(13.)
                                    .color(c),
                            );
                        }
                    });
                    ui.label(
                        RichText::new("Median ms    ·    F3  Inspect    ·    Shift+F3  Hide")
                            .size(11.)
                            .color(SUB),
                    );
                });
            });
    }

    pub(super) fn panel(&mut self, ctx: &Context) {
        if self.mode == Mode::Separate {
            egui::CentralPanel::default()
                .frame(frame().corner_radius(0))
                .show(ctx, |ui| self.contents(ui));
            return;
        }
        let size = ctx.screen_rect().size();
        let w = (size.x - 64.).clamp(280., 1270.);
        let h = (size.y - 64.).clamp(300., 854.);
        egui::Window::new("Whatever Frame Profiler")
            .id(egui::Id::new("whatever_full_profiler"))
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .movable(true)
            .default_size(vec2(w, h))
            .default_pos(pos2((size.x - w) * 0.5 - 14., (size.y - h) * 0.5 - 14.))
            .min_size(vec2(w.min(590.), h.min(364.)))
            .max_size(vec2((size.x - 34.).max(280.), (size.y - 34.).max(300.)))
            .frame(frame())
            .order(egui::Order::Foreground)
            .show(ctx, |ui| self.contents(ui));
    }

    fn contents(&mut self, ui: &mut Ui) {
        style(ui);
        let wide = ui.available_width() > 830.;
        self.header(ui, wide);
        if self.history.frames.is_empty() {
            ui.label(RichText::new("Collecting the first rendered frame…").color(SUB));
            return;
        }
        let height = ui.available_height();
        if height > 426. && wide {
            self.metrics(ui);
        }
        self.chart_controls(ui, wide);
        self.plot(ui, (height * 0.215).clamp(65., 170.), true);
        self.selection(ui, wide);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Page::Gpu, "GPU passes"),
                (Page::Cpu, "CPU stages"),
                (Page::Scripts, "Scripts"),
                (Page::Materials, "Materials"),
                (Page::Scene, "Scene"),
                (Page::Summary, "Statistics"),
            ] {
                let color = if self.page == tab { CPU } else { SUB };
                if ui
                    .selectable_label(self.page == tab, RichText::new(label).color(color).strong())
                    .clicked()
                {
                    self.page = tab;
                    self.filter.clear();
                }
            }
            if wide {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .desired_width(140.)
                            .hint_text("Filter rows"),
                    );
                });
            }
        });
        let max = (ui.available_height() - 25.).max(60.);
        egui::ScrollArea::vertical()
            .id_salt(("profile-details", self.page as u8))
            .max_height(max)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.details(ui, wide);
            });
        self.footer(ui);
    }
    fn header(&mut self, ui: &mut Ui, wide: bool) {
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(29., 29.), Sense::hover());
            ui.painter().rect_filled(r, 6., CPU);
            let line = [(5., 10.), (10., 20.), (14., 9.), (18., 20.), (24., 7.)]
                .map(|(x, y)| r.min + vec2(x, y));
            ui.painter()
                .add(Shape::line(line.to_vec(), Stroke::new(2.4_f32, BG)));
            ui.label(RichText::new("Frame profiler").strong().size(19.));
            if wide {
                ui.label(
                    RichText::new(if self.paused { "PAUSED" } else { "LIVE" })
                        .size(11.)
                        .color(if self.paused { SIM } else { CPU }),
                );
                ui.add_space(9.);
                let hz = (1000. / self.history.budget_ms).round() as u32;
                egui::ComboBox::from_id_salt("budget_hz")
                    .width(98.)
                    .selected_text(format!("{hz} FPS budget"))
                    .show_ui(ui, |ui| {
                        for fps in [30, 60, 90, 120, 144, 165, 240] {
                            if ui
                                .selectable_label(hz == fps, format!("{fps} FPS"))
                                .clicked()
                            {
                                self.history.budget_ms = 1000. / f64::from(fps);
                                self.updated = -1000.;
                            }
                        }
                    });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(if wide { "Close   F3" } else { "Close" })
                    .clicked()
                {
                    self.toggle(true);
                }
                let detached = self.mode == Mode::Separate;
                if ui
                    .button(if detached { "Dock" } else { "Pop out" })
                    .on_hover_text(if detached {
                        "Move back into the game · Ctrl+Shift+F3"
                    } else {
                        "Open on a separate display while playing · Ctrl+Shift+F3"
                    })
                    .clicked()
                {
                    self.move_inspector();
                }
                if ui
                    .button("HUD")
                    .on_hover_text("Compact overlay while playing · Shift+F3")
                    .clicked()
                {
                    self.mode = Mode::Hud;
                    self.paused = false;
                    self.choice = None;
                }
                if ui
                    .add_enabled(
                        !self.history.frames.is_empty() && self.writer.is_none(),
                        egui::Button::new("Export"),
                    )
                    .on_hover_text("Save HTML, Perfetto, JSON and CSV · Ctrl+F3")
                    .clicked()
                {
                    self.save();
                }
                if ui.button("Clear").clicked() {
                    self.history.clear();
                    self.choice = None;
                    self.updated = -1000.;
                    self.paused = false;
                }
                if self.page == Page::Scripts
                    && ui
                        .add_enabled(!self.paused, egui::Button::new("Heap snapshot"))
                        .on_hover_text("One reading per mod. Can briefly stall the simulation.")
                        .clicked()
                {
                    self.request_heap = true;
                    self.status = "Heap snapshot requested".to_string();
                }
                if ui
                    .button(
                        RichText::new(if self.paused { "Resume" } else { "Pause" })
                            .color(CPU)
                            .strong(),
                    )
                    .on_hover_text("Pause recording only. The game continues.")
                    .clicked()
                {
                    self.paused = !self.paused;
                    self.choice = if self.paused { self.latest_id() } else { None };
                }
            });
        });
    }

    fn metrics(&self, ui: &mut Ui) {
        let s = &self.stats;
        let missed = 100. * s.frames.over as f64 / (s.frames.count.max(1) as f64);
        let presented = if s.duration_ms > 0. {
            1000. * s.presents as f64 / s.duration_ms
        } else {
            0.
        };
        let fields = [
            (
                "WORLD FPS",
                format!("{:.1}", rate(s.frames.mean)),
                if s.presents > s.frames.count {
                    format!("{presented:.1} presented FPS")
                } else {
                    format!("P95 {:.2} ms", s.frames.p95)
                },
                TEXT,
            ),
            ("RENDER CPU  ·  MS", median(&s.cpu), tail(&s.cpu), CPU),
            ("WORLD GPU  ·  MS", median(&s.gpu), tail(&s.gpu), GPU),
            ("TICK CPU  ·  MS", median(&s.ticks), tail(&s.ticks), SIM),
            (
                "OVER BUDGET",
                format!("{missed:.1}%"),
                format!("{} / {} frames", s.frames.over, s.frames.count),
                if missed > 1. { WARN } else { CPU },
            ),
        ];
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 73.), Sense::hover());
        ui.painter().rect_filled(r, 6., PANEL);
        for (i, (label, v, hint, color)) in fields.iter().enumerate() {
            let x = r.left() + r.width() * i as f32 / fields.len() as f32;
            if i > 0 {
                ui.painter().vline(
                    x,
                    r.top() + 10. ..=r.bottom() - 10.,
                    Stroke::new(1_f32, RULE),
                );
            }
            let at = pos2(x + 12., r.top() + 7.);
            text(ui, at, Align2::LEFT_TOP, label, 11., SUB);
            text(ui, at + vec2(0., 13.), Align2::LEFT_TOP, v, 23., *color);
            text(ui, at + vec2(0., 42.), Align2::LEFT_TOP, hint, 11.5, SUB);
        }
    }

    fn latest_id(&self) -> Option<u64> {
        self.history
            .frames
            .iter()
            .rev()
            .find(|f| f.world().is_some())
            .or_else(|| self.history.frames.back())
            .map(Frame::id)
    }
    pub(super) fn selected(&self) -> Option<&Frame> {
        let id = self.choice.or_else(|| self.latest_id())?;
        self.history
            .frames
            .iter()
            .rev()
            .find(|f| f.id() == id)
            .or_else(|| self.history.frames.back())
    }
    fn chart_controls(&mut self, ui: &mut Ui, wide: bool) {
        ui.horizontal_wrapped(|ui| {
            for i in 0..4 {
                let col = if self.chart[i] { SERIES[i] } else { SUB };
                if ui
                    .selectable_label(self.chart[i], RichText::new(LABELS[i]).color(col).size(12.))
                    .clicked()
                {
                    self.chart[i] = !self.chart[i];
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("view_span")
                    .width(98.)
                    .selected_text(format!(
                        "{} frames",
                        self.visible.min(self.history.capacity)
                    ))
                    .show_ui(ui, |ui| {
                        for n in [60, 120, 240, 600, 1200, 2400, 4800, 7200]
                            .into_iter()
                            .filter(|n| *n <= self.history.capacity)
                        {
                            if ui
                                .selectable_value(&mut self.visible, n, format!("{n} frames"))
                                .changed()
                            {
                                self.updated = -1000.;
                            }
                        }
                        if ui
                            .selectable_value(
                                &mut self.visible,
                                self.history.capacity,
                                "Full capture",
                            )
                            .changed()
                        {
                            self.updated = -1000.;
                        }
                    });
                if wide {
                    ui.label(
                        RichText::new(format!("{:.2} ms budget", self.history.budget_ms))
                            .size(12.)
                            .color(SUB),
                    );
                }
            });
        });
    }

    fn plot(&mut self, ui: &mut Ui, height: f32, interactive: bool) {
        let size = vec2(ui.available_width(), height);
        let (r, response) = ui.allocate_exact_size(
            size,
            if interactive {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        let p = ui.painter();
        p.rect_filled(r, 5., PANEL);
        let frames = &self.history.frames;
        let length = frames.len().min(self.visible);
        if length < 2 {
            return;
        }
        let offset = frames.len() - length;
        let plot = Rect::from_min_max(
            r.min + vec2(if interactive { 44. } else { 3. }, 8.),
            r.max - vec2(8., 7.),
        );
        let budget = self.history.budget_ms;
        let scale = (self.stats.frames.p99 * 1.14).clamp(budget * 1.25, budget * 5.);
        let y = |ms: f64| plot.bottom() - plot.height() * (ms / scale).clamp(0., 1.) as f32;
        let x = |i: usize| plot.left() + plot.width() * i as f32 / (length - 1) as f32;
        for i in [0, 1, 2, 3, 4] {
            let time = i as f64 * scale / 4.;
            p.hline(plot.x_range(), y(time), Stroke::new(1_f32, RULE));
            if interactive && (height > 104. || i % 2 == 0) && (time - budget).abs() / scale > 0.13
            {
                text(
                    ui,
                    pos2(plot.left() - 8., y(time)),
                    Align2::RIGHT_CENTER,
                    format!("{time:.1}"),
                    11.,
                    SUB,
                );
            }
        }
        let limit = y(budget);
        p.extend(Shape::dashed_line(
            &[pos2(plot.left(), limit), pos2(plot.right(), limit)],
            Stroke::new(1_f32, WARN.gamma_multiply(0.8)),
            5.,
            5.,
        ));
        if interactive {
            text(
                ui,
                pos2(plot.left() - 8., limit),
                Align2::RIGHT_CENTER,
                format!("{budget:.1}"),
                11.,
                WARN,
            );
        }
        let metrics = |f: &Frame| {
            [
                Some(f.timing.frame_ms),
                Some(f.timing.cpu_ms),
                f.gpu_ms(),
                self.history.tick(f.tick).map(|s| s.ms),
            ]
        };
        let mut lines: [Vec<Pos2>; 4] = std::array::from_fn(|_| Vec::with_capacity(length));
        let mut selected = None;
        for (i, f) in frames.iter().skip(offset).enumerate() {
            if self.choice == Some(f.id()) {
                selected = Some(i);
            }
            for (j, m) in metrics(f).into_iter().enumerate() {
                if !self.chart[j] {
                    continue;
                }
                if let Some(ms) = m {
                    lines[j].push(pos2(x(i), y(ms)));
                    if ms > scale {
                        p.circle_filled(pos2(x(i), plot.top() - 2.), 1.8, SERIES[j]);
                    }
                } else if !lines[j].is_empty() {
                    p.add(Shape::line(
                        std::mem::take(&mut lines[j]),
                        Stroke::new(1.45_f32, SERIES[j]),
                    ));
                }
            }
        }
        for (j, line) in lines.into_iter().enumerate() {
            if !line.is_empty() {
                p.add(Shape::line(
                    line,
                    Stroke::new(if j == 0 { 1.1_f32 } else { 1.5_f32 }, SERIES[j]),
                ));
            }
        }
        if !interactive {
            return;
        }
        if let Some(i) = selected {
            p.vline(x(i), plot.y_range(), Stroke::new(1.5_f32, TEXT));
            for (k, v) in metrics(&frames[offset + i]).into_iter().enumerate() {
                if let Some(v) = v
                    && self.chart[k]
                {
                    p.circle_filled(pos2(x(i), y(v)), 3., SERIES[k]);
                }
            }
        }
        if let Some(at) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
        {
            let i = (((at.x - plot.left()) / plot.width()).clamp(0., 1.) * (length - 1) as f32)
                .round() as usize;
            let f = &frames[offset + i];
            let stats = metrics(f);
            p.vline(x(i), plot.y_range(), Stroke::new(1_f32, SUB));
            if response.clicked() || response.dragged() {
                self.choice = Some(f.id());
                self.paused = true;
            }
            response.on_hover_ui(|ui| {
                ui.strong(format!("Frame #{}   ·   Tick {}", f.id(), f.tick));
                for (j, m) in stats.into_iter().enumerate() {
                    ui.colored_label(SERIES[j], format!("{}   {} ms", LABELS[j], value(m)));
                }
                ui.weak("Click or drag to hold");
            });
        }
    }

    fn selection(&mut self, ui: &mut Ui, wide: bool) {
        let Some(f) = self.selected() else { return };
        let n = f.id();
        let t = &f.timing;
        let details = format!(
            "Frame #{n}     Tick {}    ·    {:.2} ms    ·    {} draws",
            f.tick, t.frame_ms, t.draw_calls
        );
        let dims = format!(
            "{} × {}  to  {} × {}    ·    {}× MSAA",
            t.render_width, t.render_height, t.width, t.height, f.counters.msaa
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(details).color(TEXT).size(13.));
            if wide && ui.available_width() > 560. {
                ui.label(RichText::new(dims).color(SUB).size(12.));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let frames = &self.history.frames;
                if ui
                    .button("Slowest")
                    .on_hover_text("Hold the slowest world frame in the graph")
                    .clicked()
                {
                    self.choice = frames
                        .iter()
                        .rev()
                        .take(self.visible)
                        .max_by(|a, b| a.timing.frame_ms.total_cmp(&b.timing.frame_ms))
                        .map(Frame::id);
                    self.paused = true;
                }
                if ui.button("Next").clicked() {
                    self.choice = frames
                        .iter()
                        .find(|f| f.id() > n)
                        .map(Frame::id)
                        .or(Some(n));
                    self.paused = true;
                }
                if ui.button("Prev").clicked() {
                    self.choice = frames
                        .iter()
                        .rev()
                        .find(|f| f.id() < n)
                        .map(Frame::id)
                        .or(Some(n));
                    self.paused = true;
                }
            });
        });
    }

    fn footer(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let adapter = self.selected().map_or("", |f| &f.timing.adapter);
            ui.label(RichText::new(adapter).size(11.5).color(SUB));
            if let Some(file) = &self.last_save {
                if ui
                    .small_button("Copy report path")
                    .on_hover_text(file.display().to_string())
                    .clicked()
                {
                    ui.ctx().copy_text(file.display().to_string());
                }
            }
            if self.status.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{} / {} frames    ·    {} lost ticks    ·    {} unmatched GPU results",
                        self.history.frames.len(),
                        self.history.capacity,
                        self.history.missed_ticks,
                        self.history.late_gpu
                    ))
                    .size(11.5)
                    .color(SUB),
                );
            } else {
                ui.label(RichText::new(&self.status).color(CPU).size(12.));
            }
        });
    }
}
