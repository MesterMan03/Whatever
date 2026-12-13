use super::*;
use engine::{
    ecs::{LightMode, Transform},
    lighting::{BakeControl, BakeQuality, Grid},
};
use serde_json::json;

pub(super) struct Finished {
    path: PathBuf,
    snapshot: Vec<u8>,
    attached: Option<SceneDocument>,
    summary: String,
}

fn name_output(entities: &mut [SceneEntity], output: &str) -> bool {
    for entity in entities {
        if !entity.enabled {
            continue;
        }
        if let Some(volume) = entity.components.get_mut("core:light_volume") {
            if volume["asset"].as_str().unwrap_or_default().is_empty() {
                volume["asset"] = json!(output);
                return true;
            }
            return false;
        }
        if name_output(&mut entity.children, output) {
            return true;
        }
    }
    false
}

impl Editor {
    pub(super) fn lighting_menu(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        if doc.transient {
            return;
        }
        if let Some(control) = &self.light_bake {
            let (done, total) = control.progress();
            ui.add(
                egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                    .text(if total == 0 {
                        "Preparing bake".into()
                    } else {
                        format!("{done} / {total}")
                    })
                    .desired_width(145.),
            );
            if ui.button("Cancel bake").clicked() {
                control.cancel();
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let available = self.live.is_none() && self.job.is_none() && self.player.is_none();
        let mut bake = None;
        let mut add = false;
        ui.menu_button("Lighting", |ui| {
            ui.set_max_width(320.);
            let mut active = 0;
            let mut sources = 0;
            let mut mixed = 0;
            for (id, source) in self
                .world
                .point_lights
                .iter()
                .chain(self.world.spot_lights.iter().map(|(i, l)| (i, &l.light)))
            {
                if self
                    .world
                    .allocator
                    .live_id(*id)
                    .is_some_and(|id| self.world.is_active(&id))
                {
                    match source.mode {
                        LightMode::Realtime => active += 1,
                        LightMode::Mixed => mixed += 1,
                        LightMode::Baked => sources += 1,
                    }
                }
            }
            let fixed = self
                .world
                .mesh_renderers
                .values()
                .filter(|m| m.bake_occluder)
                .count();
            ui.strong("Scene lighting");
            ui.label(format!(
                "{active} realtime · {mixed} mixed · {sources} baked"
            ));
            ui.label(format!("{fixed} shadow casters"));
            if let Some(renderer) = self.renderer.as_ref() {
                ui.weak(format!(
                    "{} probes loaded",
                    renderer.timings.lighting.probes
                ));
            }
            ui.separator();
            if self.world.light_volumes.is_empty() {
                ui.label(
                    "Choose Baked or Mixed on lights and Cast baked shadows on permanent meshes.",
                );
                if ui
                    .add_enabled(available, egui::Button::new("Fit volume to lights"))
                    .clicked()
                {
                    add = true;
                    ui.close();
                }
            } else {
                ui.label("Select the light volume to adjust its bounds and sample spacing.");
                for (quality, label) in [
                    (BakeQuality::Preview, "Bake preview"),
                    (BakeQuality::Final, "Bake final"),
                ] {
                    if ui
                        .add_enabled(available, egui::Button::new(label))
                        .clicked()
                    {
                        bake = Some(quality);
                        ui.close();
                    }
                }
                ui.weak(
                    "Uses the current scene. Save the scene to keep the new light field reference.",
                );
                if fixed == 0 {
                    ui.weak("Bounce and shadows need a mesh marked as a caster.");
                }
            }
        });
        if add {
            let result = self.add_light_volume();
            self.report(result);
        }
        if let Some(quality) = bake {
            let result = self.start_lighting(quality);
            self.report(result);
        }
    }

    fn add_light_volume(&mut self) -> anyhow::Result<()> {
        self.commit_inspector()?;
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        for (index, light) in self
            .world
            .point_lights
            .iter()
            .chain(self.world.spot_lights.iter().map(|(i, l)| (i, &l.light)))
        {
            if light.mode == LightMode::Realtime {
                continue;
            }
            let Some(id) = self.world.allocator.live_id(*index) else {
                continue;
            };
            if !self.world.is_active(&id) {
                continue;
            }
            let pose = self.world.world_transform(&id).unwrap_or_default();
            let position = Vec3::from(pose.position);
            low = low.min(position - Vec3::splat(light.range));
            high = high.max(position + Vec3::splat(light.range));
        }
        let (center, size) = if low.is_finite() && high.is_finite() {
            ((high + low) * 0.5, (high - low).ceil().max(Vec3::splat(1.)))
        } else {
            (self.target, Vec3::new(16., 8., 16.))
        };
        let mut volume = engine::ecs::LightVolume {
            size: size.to_array(),
            ..Default::default()
        };
        while Grid::new(center, &volume).is_err() && volume.spacing < 10000. {
            volume.spacing *= 2.;
        }
        Grid::new(center, &volume)?;
        let transform = Transform {
            position: center.to_array(),
            ..Default::default()
        };
        let mut entity = SceneEntity {
            name: "Light Volume".into(),
            ..Default::default()
        };
        entity
            .components
            .insert("core:light_volume".into(), json!(volume));
        entity
            .components
            .insert("core:transform".into(), json!(transform));
        let doc = self.document.as_mut().context("open a scene")?;
        doc.checkpoint();
        doc.selected = vec![doc.scene.entities.len()];
        doc.scene.entities.push(entity);
        self.sync_selection();
        self.preview_dirty = true;
        Ok(())
    }

    fn start_lighting(&mut self, quality: BakeQuality) -> anyhow::Result<()> {
        self.commit_inspector()?;
        let project = self.project.clone().context("open a project")?;
        let doc = self.document.as_ref().context("open a scene")?;
        ensure!(
            !doc.transient && self.job.is_none() && self.live.is_none(),
            "stop Play before baking"
        );
        let path = doc.path.clone();
        let (owner, root) = &self.mod_roots[self.scene_owner(&path)?];
        let owner = owner.clone();
        let manifest: engine::mods::ModManifest =
            toml::from_str(&std::fs::read_to_string(root.join("mod.toml"))?)?;
        let base = engine::sandbox::resolve_contained(
            root,
            manifest
                .mounts
                .get("scenes")
                .map(String::as_str)
                .unwrap_or("scenes"),
        )?;
        let relative = if let Ok(name) = path.strip_prefix(&base) {
            name.to_owned()
        } else {
            path.canonicalize()?
                .strip_prefix(base.canonicalize()?)
                .context("scene must belong to the owning mod's scenes directory")?
                .to_owned()
        };
        let stem = relative
            .with_extension("")
            .to_string_lossy()
            .replace('\\', "/");
        let asset = format!("{owner}://lighting/{stem}.wlight");
        let snapshot = serde_json::to_vec(&doc.scene)?;
        let mut scene = doc.scene.clone();
        let attach = name_output(&mut scene.entities, &asset);
        let (sender, receiver) = mpsc::channel();
        let control = Arc::new(BakeControl::default());
        let worker = control.clone();
        std::thread::Builder::new()
            .name("lighting bake".into())
            .spawn(move || {
                let result = project
                    .bake_lighting(&owner, &scene, quality, &worker)
                    .map(|report| {
                        let summary = format!(
                            "{} probes · {} triangles · {} baked · {} mixed · {}",
                            report.volume.grid.count(),
                            report.triangles,
                            report.baked,
                            report.mixed,
                            report.asset
                        );
                        Finished {
                            path,
                            snapshot,
                            attached: attach.then_some(scene),
                            summary,
                        }
                    })
                    .map_err(|e| format!("{e:#}"));
                let _ = sender.send(JobEvent::Lighting(result));
            })?;
        self.light_bake = Some(control);
        self.job_label = format!("Baking {quality:?} lighting");
        self.job = Some(receiver);
        Ok(())
    }

    pub(super) fn finish_lighting(&mut self, result: Finished) -> anyhow::Result<()> {
        self.refresh_file_inventory()?;
        self.studio.invalidate_assets();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.reload_light_volume();
        }
        let unchanged = if let Some(doc) = &self.document {
            doc.path == result.path
                && !self.inspector_dirty
                && serde_json::to_vec(&doc.scene)? == result.snapshot
        } else {
            false
        };
        let mut text = result.summary;
        if !unchanged {
            text.push_str(" · Scene changed during bake. Rebuild to use current edits.");
        } else if let Some(scene) = result.attached {
            let doc = self.document.as_mut().context("open a scene")?;
            doc.checkpoint();
            doc.scene = scene;
            self.sync_selection();
            self.preview_dirty = true;
            text.push_str(" · Save the scene to keep this link.");
        }
        self.status = text.clone();
        self.logs.push(text);
        Ok(())
    }

    pub(super) fn draw_light_volume(&self, ui: &egui::Ui) {
        let Some(id) = self.selected_id() else {
            return;
        };
        let Some(settings) = self.world.light_volumes.get(&id.index) else {
            return;
        };
        let transform = self.world.world_transform(&id).unwrap_or_default();
        let Ok(grid) = Grid::new(transform.position.into(), settings) else {
            return;
        };
        let painter = ui
            .painter()
            .with_clip_rect(self.viewport.intersect(ui.clip_rect()));
        let color = egui::Color32::from_rgb(125, 215, 244);
        let extent = Vec3::from(settings.size);
        let corner = |i: usize| {
            grid.min
                + extent * Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32)
        };
        for i in 0..8 {
            for axis in [1, 2, 4] {
                if i & axis == 0
                    && let Some(line) = self.screen_line(corner(i), corner(i | axis))
                {
                    painter.line_segment(line, (1.6, color));
                }
            }
        }
        // Subsample large lattices for the editor overlay only.
        let stride = grid.count().div_ceil(480).max(1);
        for i in (0..grid.count()).step_by(stride) {
            if let Some(p) = self.screen_point(grid.position(i)) {
                painter.circle_filled(p, 1.35, color.gamma_multiply(0.65));
            }
        }
    }
}
