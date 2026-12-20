use super::panel::{CPU, GPU, PANEL, RULE, SIM, SUB, TEXT, WARN};
use super::{Page, Profiler};
use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Ui, pos2, vec2};
use std::collections::BTreeMap;
use whatever_engine::profiler::{Distribution, Frame};
use whatever_engine::renderer::{GpuStage, Submission};

/// Shader groups can occur several times in one frame (multiple feeds,
/// batching breaks). A missing sub-timing invalidates just that frame's cost.
#[derive(Default)]
struct Cost {
    draws: u64,
    triangles: u64,
    frames: u64,
    timed: u64,
    total_ms: f64,
    current: Option<u64>,
    current_ms: Option<f64>,
}

impl Cost {
    fn record(&mut self, frame: u64, draws: u32, triangles: u64, ms: Option<f64>) {
        self.draws += u64::from(draws);
        self.triangles += triangles;
        if self.current != Some(frame) {
            if let Some(t) = self.current_ms {
                self.total_ms += t;
                self.timed += 1;
            }
            self.frames += 1;
            self.current = Some(frame);
            self.current_ms = Some(0.);
        }
        self.current_ms = self.current_ms.zip(ms).map(|(a, b)| a + b);
    }
    fn mean(&self) -> Option<f64> {
        let n = self.timed + u64::from(self.current_ms.is_some());
        (n > 0).then(|| (self.total_ms + self.current_ms.unwrap_or_default()) / n as f64)
    }
}

#[cfg(test)]
#[test]
fn material_cost_counts_zero_but_skips_missing_or_partial_groups() {
    let mut group = Cost::default();
    group.record(5, 1, 3, None);
    assert_eq!(group.mean(), None);
    group.record(4, 1, 3, Some(0.));
    assert_eq!(group.mean(), Some(0.));
    group.record(3, 1, 4, Some(0.5));
    group.record(3, 1, 3, Some(1.));
    group.record(2, 1, 4, Some(10.));
    group.record(2, 2, 1, None);
    assert_eq!(group.mean(), Some(0.75));
    assert_eq!((group.frames, group.draws, group.triangles), (4, 7, 18));
}

struct Rows<'a> {
    ui: &'a mut Ui,
    search: String,
    budget: f64,
    count: usize,
    wide: bool,
}
impl Rows<'_> {
    fn title(&mut self, label: impl Into<String>, color: Color32) {
        self.ui
            .label(RichText::new(label.into()).color(color).size(12.).strong());
    }
    fn match_name(&self, name: &str) -> bool {
        self.search.is_empty() || name.to_lowercase().contains(&self.search)
    }
    fn row(&mut self, name: &str, context: &str, ms: Option<f64>, color: Color32, indent: usize) {
        if !self.match_name(name) && !self.match_name(context) {
            return;
        }
        self.count += 1;
        let ui = &mut self.ui;
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 21.), Sense::hover());
        let p = ui.painter();
        if response.hovered() {
            p.rect_filled(r, 2., RULE);
        } else if self.count.is_multiple_of(2) {
            p.rect_filled(r, 2., PANEL);
        }
        let mid = r.center().y;
        let bar_width = (r.width() * 0.22).clamp(35., 300.);
        let bar_right = r.right() - 85.;
        let start = bar_right - bar_width;
        let left = r.left() + 9. + indent.min(9) as f32 * 12.;
        let meta = if self.wide { start - 252. } else { start - 8. };
        p.with_clip_rect(
            Rect::from_min_max(pos2(left.min(meta), r.top()), pos2(meta - 6., r.bottom()))
                .intersect(ui.clip_rect()),
        )
        .text(
            pos2(left, mid),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.5),
            if indent > 0 { SUB } else { TEXT },
        );
        if self.wide {
            p.with_clip_rect(
                Rect::from_min_max(pos2(meta, r.top()), pos2(start - 7., r.bottom()))
                    .intersect(ui.clip_rect()),
            )
            .text(
                pos2(meta, mid),
                Align2::LEFT_CENTER,
                context,
                FontId::proportional(12.),
                SUB,
            );
        }
        let bar = Rect::from_min_size(pos2(start, mid - 3.), vec2(bar_width, 6.));
        p.rect_filled(bar, 2., RULE);
        if let Some(ms) = ms {
            if ms > 0. {
                let fraction = (ms / self.budget).clamp(0., 1.) as f32;
                p.rect_filled(
                    Rect::from_min_size(bar.min, vec2((bar_width * fraction).max(1.), 6.)),
                    2.,
                    color,
                );
            }
            p.text(
                pos2(r.right() - 7., mid),
                Align2::RIGHT_CENTER,
                format!("{ms:.3} ms"),
                FontId::monospace(11.5),
                if ms > self.budget { WARN } else { color },
            );
        } else {
            p.text(
                pos2(r.right() - 7., mid),
                Align2::RIGHT_CENTER,
                "—",
                FontId::monospace(12.),
                SUB,
            );
        }
        response.on_hover_ui(|ui| {
            ui.label(name);
            if !context.is_empty() {
                ui.weak(context);
            }
            if let Some(ms) = ms {
                ui.colored_label(
                    color,
                    format!(
                        "{ms:.4} ms   ·   {:.2}% of the selected frame budget",
                        100. * ms / self.budget
                    ),
                );
            } else {
                ui.weak("No hardware timing for this range");
            }
        });
    }
    fn summary(&mut self, name: &str, d: &Distribution, color: Color32) {
        self.row(
            name,
            &format!(
                "{} samples    P95 {:.2}    P99 {:.2}",
                d.count, d.p95, d.p99
            ),
            (d.count > 0).then_some(d.mean),
            color,
            0,
        );
    }
    fn pair(&mut self, name: &str, val: impl ToString, other: &str, value: impl ToString) {
        if !self.match_name(name) && !self.match_name(other) {
            return;
        }
        self.count += 1;
        let (rect, _) = self
            .ui
            .allocate_exact_size(vec2(self.ui.available_width(), 20.), Sense::hover());
        let p = self.ui.painter();
        if self.count.is_multiple_of(2) {
            p.rect_filled(rect, 1., PANEL);
        }
        for (i, (key, val)) in [(name, val.to_string()), (other, value.to_string())]
            .iter()
            .enumerate()
        {
            let at = rect.left() + rect.width() * 0.5 * i as f32;
            p.text(
                pos2(at + 8., rect.center().y),
                Align2::LEFT_CENTER,
                key,
                FontId::proportional(12.),
                SUB,
            );
            p.text(
                pos2(at + rect.width() * 0.5 - 16., rect.center().y),
                Align2::RIGHT_CENTER,
                val,
                FontId::monospace(12.),
                TEXT,
            );
        }
    }

    fn gpu(&mut self, f: &Frame) {
        if f.gpu.is_empty() {
            self.title("Waiting for the GPU result for this frame", SUB);
        }
        for g in &f.gpu {
            let category = match g.submission {
                Submission::World => "World render",
                Submission::Endpoint => "Real endpoint",
                Submission::Copy => "Present copy",
            };
            let info = if g.partial {
                "Partial timing".into()
            } else if let Some(n) = g.total_ms {
                format!("{n:.3} ms")
            } else {
                "GPU timestamps unavailable".into()
            };
            self.title(
                format!(
                    "{category}   /   {info}     ·     Indented work is included in its parent pass"
                ),
                GPU,
            );
            for s in &g.spans {
                let w = &s.work;
                let stats = if w.draws == 0 {
                    String::new()
                } else {
                    format!(
                        "{} draws    {} instances    {} tris",
                        w.draws, w.instances, w.triangles
                    )
                };
                let name = if s.label.is_empty() {
                    s.stage.label().to_string()
                } else {
                    format!("{}   ·   {}", s.stage.label(), s.label)
                };
                self.row(
                    &name,
                    &stats,
                    s.ms,
                    if s.parent.is_some() {
                        Color32::from_rgb(151, 142, 201)
                    } else {
                        GPU
                    },
                    usize::from(s.parent.is_some()),
                );
            }
        }
    }

    fn cpu(&mut self, f: &Frame) {
        self.title(
            format!(
                "Render thread   /   {:.3} ms    ·    Includes driver calls",
                f.timing.cpu_ms
            ),
            CPU,
        );
        for span in &f.spans {
            self.row(
                &span.name,
                &format!("+{:.3} ms", span.start_ms - f.start_ms),
                Some(span.ms),
                if span.name == "Wait for surface" {
                    WARN
                } else {
                    CPU
                },
                0,
            );
            if span.name == "Main view" {
                self.row(
                    "Draw preparation",
                    "Included above",
                    Some(f.counters.batching_ms),
                    CPU,
                    1,
                );
            }
        }
        self.title(
            "Display and pacing    ·    GPU work overlaps the display wait",
            SUB,
        );
        self.row(
            "Acquire",
            "Inside Wait for surface when staged",
            Some(f.timing.acquire_ms),
            SUB,
            0,
        );
        if let Some(ms) = f.endpoint_cpu_ms {
            self.row(
                "Real endpoint",
                "CPU cost of second submission",
                Some(ms),
                CPU,
                0,
            );
            self.row(
                "Endpoint acquire",
                "Surface acquisition",
                f.endpoint_acquire_ms,
                SUB,
                0,
            );
        }
        self.row(
            "Between world presents",
            "Wall time",
            Some(f.timing.frame_ms),
            TEXT,
            0,
        );
    }

    fn scene(&mut self, f: &Frame) {
        let c = f.counters;
        let t = &f.timing;
        let work = f.work();
        let mib = |v: Option<u64>| {
            v.map_or_else(
                || "Unavailable".into(),
                |bytes| format!("{:.1} MiB", bytes as f64 / 1048576.),
            )
        };
        self.title("Process memory    /    Latest sample", TEXT);
        self.pair(
            "Resident RAM",
            mib(c.memory.resident),
            "Private commit",
            mib(c.memory.private),
        );
        self.pair(
            "GPU local usage",
            mib(c.memory.local),
            "DXGI budget",
            mib(c.memory.budget),
        );
        self.title(
            "Geometry    /    Per-pass submissions include depth and secondary views",
            CPU,
        );
        self.pair("Visible meshes", c.visible, "Loaded meshes", c.meshes);
        self.pair(
            "Draws",
            t.draw_calls,
            "Draws saved",
            t.unbatched_draw_calls.saturating_sub(t.draw_calls),
        );
        self.pair(
            "Submitted triangles",
            work.triangles,
            "Instances",
            work.instances,
        );
        self.pair(
            "Mesh uploads",
            c.uploads,
            "Total staged",
            format!("{:.1} KiB", c.bytes as f64 / 1024.),
        );
        self.pair(
            "GPU skin dispatches",
            c.skin_dispatches,
            "Skinned vertices",
            c.skinned_vertices,
        );
        self.pair(
            "Joint palettes",
            format!("{:.1} KiB", c.palette_bytes as f64 / 1024.),
            "CPU vertex data",
            format!(
                "{:.1} KiB",
                c.bytes.saturating_sub(c.palette_bytes) as f64 / 1024.
            ),
        );
        self.pair("Pipeline keys", c.pipelines, "Camera feeds", c.cameras);
        self.pair(
            "Display",
            format!("{} × {}", t.width, t.height),
            "3D image",
            format!("{} × {}", t.render_width, t.render_height),
        );
        let method = |name| match name {
            "auto" => "Auto",
            "native" => "Native",
            "nis" => "NVIDIA NIS",
            "fsr1" => "AMD FSR 1",
            "fsr3" => "AMD FSR 3.1",
            "motion" => "Motion interpolation",
            "off" => "Off",
            "metalFxSpatial" => "MetalFX Spatial",
            "metalFxTemporal" => "MetalFX Temporal",
            "bilinear" => "Bilinear",
            _ => "—",
        };
        self.pair(
            "Upscaler requested",
            method(t.requested_upscaler.key()),
            "Active upscaler",
            method(&t.upscaler),
        );
        self.pair(
            "Frame generation",
            method(&t.frame_generator),
            "Total presents",
            t.presented_frames,
        );
        self.pair(
            "World frames",
            t.frame_number,
            "Generated presents",
            t.generated_frames,
        );
        self.pair(
            "VSync",
            if t.vsync { "On" } else { "Off" },
            "Frame cap",
            t.fps_cap
                .map_or_else(|| "None".into(), |v| format!("{v:.1}")),
        );
        let l = t.lighting;
        self.title("Lighting", SIM);
        self.pair("Local lights", l.active, "Visible", l.visible);
        self.pair("Overflow", l.overflow, "Peak per tile", l.max_tile_lights);
        self.pair("Baked lights", l.baked, "Probes", l.probes);
        self.pair(
            "Shadow faces",
            l.shadow_faces,
            "Shadow draws",
            l.shadow_draws,
        );
        self.pair(
            "Shadow overflow",
            l.shadow_overflow,
            "Light data",
            format!("{:.1} KiB", l.upload_bytes as f64 / 1024.),
        );
        self.row("Light preparation", "CPU", Some(l.prepare_ms), CPU, 0);
        let r = t.reflections;
        self.title("Transparent planar reflections", GPU);
        self.pair("Candidates", r.candidates, "Occluded panes", r.occluded);
        self.pair("Visible panes", r.visible, "Shared planes", r.planes);
        self.pair("Updates", r.passes, "Pixels", r.pixels);
        self.pair("Reused", r.cached, "Deferred", r.deferred);
        self.pair(
            "Source triangles",
            r.source_triangles,
            "Rendered triangles",
            r.triangles,
        );
        self.pair("Meshes", r.meshes, "Culled", r.culled_meshes);
        self.pair("Lower LODs", r.lod_meshes, "Budget drops", r.dropped);
        self.row("Glass preparation", "CPU", Some(r.prepare_ms), CPU, 0);
        self.row("Glass encoding", "CPU", Some(r.encode_ms), CPU, 0);
        self.row(
            "Glass render",
            "GPU",
            f.world().and_then(|g| g.reflection_ms),
            GPU,
            0,
        );
    }
}

impl Profiler {
    pub(super) fn details(&self, ui: &mut Ui, wide: bool) {
        let Some(f) = self.selected() else { return };
        let mut rows = Rows {
            ui,
            search: self.filter.trim().to_lowercase(),
            budget: self.history.budget_ms,
            count: 0,
            wide,
        };
        rows.ui.spacing_mut().item_spacing.y = 2.;
        match self.page {
            Page::Gpu => rows.gpu(f),
            Page::Cpu => rows.cpu(f),
            Page::Scripts => self.scripts(f, &mut rows),
            Page::Materials => self.materials(&mut rows),
            Page::Scene => rows.scene(f),
            Page::Summary => self.summary(&mut rows),
        }
        if rows.count == 0 && !rows.search.is_empty() {
            rows.ui.weak("No rows match the filter.");
        }
    }
    fn scripts(&self, f: &Frame, rows: &mut Rows<'_>) {
        let Some(t) = self.history.tick(f.tick) else {
            rows.title(
                "No captured timing for this tick. Select a newer frame.",
                SUB,
            );
            return;
        };
        rows.title(
            format!(
                "Tick {}   /   {:.3} ms at {:.0} Hz    ·    {} entities    ·    {} commands",
                t.number, t.ms, t.rate, t.entities, t.commands
            ),
            SIM,
        );
        for span in &t.spans {
            rows.row(
                &span.name,
                &format!("+{:.3} ms", span.start_ms - t.start_ms),
                Some(span.ms),
                SIM,
                0,
            );
        }
        for script in &t.scripts {
            let stats = self
                .history
                .ticks
                .iter()
                .rev()
                .filter(|s| s.number <= t.number)
                .flat_map(|tick| &tick.scripts)
                .find(|it| it.id == script.id && it.memory.is_some())
                .and_then(|it| it.memory.as_ref());
            let memory = stats
                .map(|v| {
                    let mib = |key: &str| v[key].as_f64().unwrap_or_default() / 1048576.;
                    if v["backend"] == "jsc" {
                        format!(
                            "{:.1} MiB used   /   {:.1} MiB reserved",
                            mib("heapUsedBytes"),
                            mib("heapCapacityBytes")
                        )
                    } else {
                        format!("{:.1} MiB linear memory", mib("linearMemoryBytes"))
                    }
                })
                .unwrap_or_else(|| "Manual heap snapshot available".into());
            rows.title(format!("{}    /    {memory}", script.id), SIM);
            if let Some(scores) = self
                .history
                .ticks
                .iter()
                .rev()
                .filter(|tick| tick.number <= t.number)
                .flat_map(|tick| &tick.scripts)
                .find(|other| other.id == script.id && !other.orchestra.is_empty())
                .map(|other| &other.orchestra)
            {
                for score in scores {
                    rows.title(
                        format!(
                            "Orchestra   /   last {} jobs    ·    peak {} of {} musicians    ·    {:.2} ms",
                            score["jobs"],
                            score["peak"],
                            score["musicians"],
                            score["elapsedMs"].as_f64().unwrap_or_default()
                        ),
                        SIM,
                    );
                    if let Some(times) = score["jobMs"].as_array() {
                        for (i, duration) in times.iter().take(32).enumerate() {
                            rows.row(
                                &format!("Job {}    /    musician {}", i + 1, score["lanes"][i]),
                                &format!(
                                    "+{:.2} ms",
                                    score["startMs"][i].as_f64().unwrap_or_default()
                                ),
                                duration.as_f64(),
                                SIM,
                                1,
                            );
                        }
                    }
                }
            }
            let host: f64 = script.calls.values().map(|c| c.ms).sum();
            rows.row(
                &script.id,
                &format!("Host calls {host:.3} ms"),
                Some(script.ms),
                SIM,
                0,
            );
            for s in &script.scopes {
                rows.row(
                    &s.name,
                    &format!("+{:.3} ms", s.start_ms - script.start_ms),
                    Some(s.ms),
                    SIM,
                    s.depth as usize + 1,
                );
            }
            if !script.calls.is_empty() {
                rows.title("Native operations    ·    Included in mod time", CPU);
                let mut calls: Vec<_> = script.calls.iter().collect();
                calls.sort_by(|a, b| b.1.ms.total_cmp(&a.1.ms));
                for (op, c) in calls {
                    rows.row(
                        op,
                        &format!("{} calls   peak {:.3} ms", c.count, c.max_ms),
                        Some(c.ms),
                        CPU,
                        1,
                    );
                }
            }
        }
    }

    fn materials(&self, rows: &mut Rows<'_>) {
        rows.title(
            "Shader groups    /    Mean GPU time when drawn in the displayed frame range",
            GPU,
        );
        let mut totals = BTreeMap::<(&str, &str, &str), Cost>::new();
        for f in self.history.frames.iter().rev().take(self.visible) {
            let Some(g) = f.world() else { continue };
            for s in &g.spans {
                let Some(i) = s.parent else { continue };
                let key = (g.spans[i].stage.label(), s.stage.label(), s.label.as_str());
                totals
                    .entry(key)
                    .or_default()
                    .record(f.id(), s.work.draws, s.work.triangles, s.ms);
            }
        }
        let mut rows_by_cost: Vec<_> = totals.into_iter().collect();
        rows_by_cost.sort_unstable_by(|a, b| {
            b.1.mean()
                .unwrap_or(-1.)
                .total_cmp(&a.1.mean().unwrap_or(-1.))
        });
        for ((target, pass, name), record) in rows_by_cost {
            let (draws, tris, count) = (record.draws, record.triangles, record.frames);
            let name = if name.is_empty() { pass } else { name };
            let stage = if pass == GpuStage::Depth.label() {
                " · Depth"
            } else {
                ""
            };
            rows.row(
                &format!("{target}{stage}   /   {name}"),
                &format!(
                    "{count} frames   {} draws   {} tris",
                    draws / count.max(1),
                    tris / count.max(1)
                ),
                record.mean(),
                GPU,
                0,
            );
        }
        if rows.count == 0 && rows.search.is_empty() {
            rows.ui.weak("Waiting for material groups");
        }
    }

    fn summary(&self, rows: &mut Rows<'_>) {
        let stats = &self.stats;
        rows.title("Means and percentiles    /    Displayed frame range", TEXT);
        for (i, (label, d, color)) in [
            ("World frame", &stats.frames, TEXT),
            ("Render CPU", &stats.cpu, CPU),
            ("Main submission GPU", &stats.gpu, GPU),
            ("Simulation tick", &stats.ticks, SIM),
        ]
        .into_iter()
        .enumerate()
        {
            rows.summary(label, d, color);
            if i == 0 && d.count > 0 {
                rows.pair(
                    "Median",
                    format!("{:.2} ms", d.p50),
                    "Longest",
                    format!("{:.2} ms", d.max),
                );
            }
        }
        rows.pair(
            "World frames",
            stats.frames.count,
            "Presented frames",
            stats.presents,
        );
        rows.pair(
            "Above budget",
            stats.frames.over,
            "Frame budget",
            format!("{:.3} ms", rows.budget),
        );
        rows.pair(
            "Missed ticks",
            self.history.missed_ticks,
            "Unmatched GPU",
            self.history.late_gpu,
        );
        let selected = || self.history.frames.iter().rev().take(self.visible);
        rows.title("Render CPU    ·    Active frames", CPU);
        let mut costs = BTreeMap::<&str, Vec<f64>>::new();
        for f in selected() {
            for s in &f.spans {
                costs.entry(&s.name).or_default().push(s.ms);
            }
        }
        for (name, list) in costs {
            rows.summary(
                name,
                &Distribution::from_samples(list.into_iter(), rows.budget),
                CPU,
            );
        }
        rows.title("GPU ranges    ·    Active frames", GPU);
        let mut costs = BTreeMap::<&str, Vec<f64>>::new();
        for f in selected() {
            let Some(g) = f.world() else { continue };
            let mut combined = BTreeMap::<&str, f64>::new();
            for s in &g.spans {
                if s.parent.is_none()
                    && let Some(ms) = s.ms
                {
                    *combined.entry(s.stage.label()).or_default() += ms;
                }
            }
            for (name, total) in combined {
                costs.entry(name).or_default().push(total);
            }
        }
        for (name, list) in costs {
            rows.summary(
                name,
                &Distribution::from_samples(list.into_iter(), rows.budget),
                GPU,
            );
        }
    }
}
