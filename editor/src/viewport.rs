use super::*;
use engine::ecs::{EntityId, Transform};
use glam::{Quat, Vec2};

/// Welcome and hidden/collapsed views have no scene rectangle to send to the GPU.
pub(super) fn physical_viewport(
    rect: egui::Rect,
    pixels_per_point: f32,
    surface: [u32; 2],
) -> Option<[u32; 4]> {
    if !rect.is_finite()
        || !rect.is_positive()
        || !pixels_per_point.is_finite()
        || pixels_per_point <= 0.0
    {
        return None;
    }
    let physical =
        egui::Rect::from_min_max(rect.min * pixels_per_point, rect.max * pixels_per_point);
    if !physical.is_finite() {
        return None;
    }
    let clipped = physical.intersect(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(surface[0] as f32, surface[1] as f32),
    ));
    if !clipped.is_positive() {
        return None;
    }
    let x = clipped.min.x.floor() as u32;
    let y = clipped.min.y.floor() as u32;
    let width = (clipped.max.x.ceil() as u32).saturating_sub(x);
    let height = (clipped.max.y.ceil() as u32).saturating_sub(y);
    (width > 0 && height > 0).then_some([x, y, width, height])
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tool {
    #[default]
    Select,
    Move,
    Rotate,
    Scale,
}

#[derive(Clone)]
pub(super) struct Snap {
    pub enabled: bool,
    pub move_units: f32,
    pub rotate: f32,
    pub scale: f32,
}
impl Default for Snap {
    fn default() -> Self {
        Self {
            enabled: false,
            move_units: 1.0,
            rotate: 15.0,
            scale: 0.1,
        }
    }
}
impl Snap {
    fn step(&self, tool: Tool, m: egui::Modifiers) -> f32 {
        let index =
            usize::from(m.shift) | usize::from(m.ctrl || m.command) << 1 | usize::from(m.alt) << 2;
        let values = match tool {
            Tool::Rotate => [self.rotate, 45.0, 15.0, 10.0, 5.0, 1.0, 0.5, 0.1],
            Tool::Scale => [self.scale, 0.5, 0.1, 0.05, 0.025, 0.01, 0.005, 0.001],
            _ => [self.move_units, 1.0, 0.5, 0.25, 0.1, 0.05, 0.01, 0.001],
        };
        if index == 0 && !self.enabled {
            0.0
        } else {
            values[index]
        }
    }
}
fn quantize(value: f32, step: f32) -> f32 {
    if step > 0.0 {
        (value / step).round() * step
    } else {
        value
    }
}
fn matrix(t: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::from(t.scale),
        Quat::from_array(t.rotation),
        Vec3::from(t.position),
    )
}
fn line_distance(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let d = b - a;
    let fraction = ((point - a).dot(d) / d.length_sq().max(1.0)).clamp(0.0, 1.0);
    point.distance(a + d * fraction)
}
impl Editor {
    pub(super) fn origins_visible(&self) -> bool {
        !self.scene_readonly()
            && self
                .show_origins
                .unwrap_or(self.world.allocator.len() <= 96)
    }
    /// Transform-only groups often have a zero pivot. Frame their visible
    /// descendants instead of sending the user to the world origin.
    pub(super) fn frame_group(&mut self) -> bool {
        let Some(doc) = &self.document else {
            return false;
        };
        let Some(group) = entity_at(&doc.scene.entities, &doc.selected) else {
            return false;
        };
        if (self.studio.preview.is_none()
            && (group.children.is_empty() || group.components.contains_key("core:mesh_renderer")))
            || self.live.is_some()
        {
            return false;
        }
        let mut paths = Vec::new();
        hierarchy::entity_paths(&doc.scene.entities, &mut Vec::new(), &mut paths);
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for (path, id) in paths.iter().zip(self.world.allocator.alive_entity_ids()) {
            if (self.studio.preview.is_none() && !path.starts_with(&doc.selected))
                || !self.world.is_active(&id)
            {
                continue;
            }
            let Some(mesh) = self.world.mesh_renderers.get(&id.index) else {
                continue;
            };
            let Some(transform) = self.world.world_transform(&id) else {
                continue;
            };
            let key = (mesh.mesh.clone(), mesh.scene.clone());
            if !self.mesh_cache.contains_key(&key)
                && let Ok(data) =
                    engine::renderer::load_mesh_scene(&self.vfs, &mesh.mesh, mesh.scene.as_deref())
            {
                self.mesh_cache.insert(key.clone(), data);
            }
            if let Some(model) = self.mesh_cache.get(&key) {
                let world = matrix(&transform);
                for v in &model.vertices {
                    let p = world.transform_point3(Vec3::from(v.position));
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
        }
        if !lo.is_finite() || !hi.is_finite() {
            return false;
        }
        self.preview_camera = None;
        self.target = (lo + hi) * 0.5;
        let aspect = self.viewport.width() / self.viewport.height().max(1.);
        self.distance = (1.48 * lo.distance(hi) / aspect.clamp(0.25, 1.)).clamp(0.5, 10000.);
        true
    }

    pub(super) fn view_projection(&self) -> Mat4 {
        if let Some((pose, camera)) = self.scene_camera() {
            return engine::renderer::view_proj_from_entity(
                &pose,
                &camera,
                self.viewport.width() / self.viewport.height().max(1.0),
            );
        }
        Mat4::perspective_rh(
            45_f32.to_radians(),
            self.viewport.width() / self.viewport.height().max(1.0),
            0.01,
            100000.0,
        ) * Mat4::look_at_rh(self.camera_position(), self.target, Vec3::Y)
    }
    pub(super) fn screen_point(&self, point: Vec3) -> Option<egui::Pos2> {
        let clip = self.view_projection() * point.extend(1.0);
        if clip.w < 0.01 {
            return None;
        }
        let p = clip.truncate() / clip.w;
        Some(egui::pos2(
            self.viewport.left() + (p.x + 1.0) * 0.5 * self.viewport.width(),
            self.viewport.top() + (1.0 - p.y) * 0.5 * self.viewport.height(),
        ))
    }
    pub(super) fn selected_id(&self) -> Option<EntityId> {
        let doc = self.document.as_ref()?;
        if self.live.is_some() {
            return entity_at(&doc.scene.entities, &doc.selected)?
                .script_id
                .as_deref()
                .and_then(EntityId::parse)
                .filter(|id| self.world.is_alive(id));
        }
        // Instantiation preserves authored sibling order. Follow just the selected
        // branch instead of flattening the scene for each overlay and handle.
        let (&root, children) = doc.selected.split_first()?;
        let mut id = *self.world.root_order.get(root)?;
        for &child in children {
            let index = *self.world.children.get(&id.index)?.get(child)?;
            id = self.world.allocator.live_id(index)?;
        }
        Some(id)
    }

    /// Only the transform value in the document and inspector changes during
    /// a drag. Play sends its own edits to the simulation in live_changes.
    pub(super) fn write_transform(
        &mut self,
        pose: Transform,
        data: serde_json::Value,
        checkpoint: bool,
    ) -> anyhow::Result<()> {
        let doc = self.document.as_mut().context("open a scene")?;
        if checkpoint || doc.transient {
            doc.checkpoint_row();
        }
        doc.dirty = true;
        entity_mut(&mut doc.scene.entities, &doc.selected)
            .context("selected entity")?
            .components
            .insert("core:transform".into(), data.clone());
        if let Some(draft) = &mut self.inspector_entity {
            draft
                .components
                .insert("core:transform".into(), data.clone());
            self.inspector_dirty = false;
            self.inspector_error = None;
        } else {
            self.sync_selection();
        }
        if self.preview_dirty || self.live.is_some() {
            return Ok(());
        }
        let Some(id) = self.selected_id() else {
            self.preview_dirty = true;
            return Ok(());
        };
        // Preserve the preview world and all mesh, text and texture caches.
        if let Some(current) = self.world.transforms.get_mut(&id.index) {
            *current = pose;
        } else if !self.world.set_component(&id, "core:transform", data) {
            // Moving a group with no local pose adds its first transform.
            self.preview_dirty = true;
            return Ok(());
        }
        if let Some(renderer) = &mut self.renderer {
            for command in engine::script::RenderCommand::upsert_hierarchy(&self.world, [id]) {
                engine::renderer::apply_render_command(&command, renderer, &self.world, &self.vfs);
            }
        }
        Ok(())
    }

    fn axes(&self) -> Option<(egui::Pos2, [(egui::Pos2, Vec3); 3])> {
        let transform = self.edit_pose()?;
        let origin = Vec3::from(transform.position);
        let center = self.screen_point(origin)?;
        let size = (self.camera_position().distance(origin) * 0.13).max(0.1);
        let rotation = Quat::from_array(transform.rotation);
        let mut axes = [(center, Vec3::ZERO); 3];
        for (index, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let direction = rotation * axis;
            axes[index] = (
                self.screen_point(origin + direction * size)
                    .unwrap_or(center),
                direction,
            );
        }
        Some((center, axes))
    }
    fn handle_at(&self, point: egui::Pos2) -> Option<usize> {
        if self.tool == Tool::Select {
            return None;
        }
        if self.tool == Tool::Rotate {
            return (0..3)
                .filter_map(|axis| {
                    let distance = self
                        .ring_segments(axis)
                        .iter()
                        .map(|points| line_distance(point, points[0], points[1]))
                        .fold(f32::INFINITY, f32::min);
                    (distance < 8.0).then_some((axis, distance))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(axis, _)| axis);
        }
        let (center, axes) = self.axes()?;
        if point.distance(center) < 8.0 {
            return Some(3);
        }
        axes.iter()
            .enumerate()
            .filter_map(|(index, (end, _))| {
                let distance = line_distance(point, center, *end);
                (distance < 8.0 && end.distance(center) > 12.0).then_some((index, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }
    fn pick(&mut self, point: egui::Pos2) -> Option<Vec<usize>> {
        let doc = self.document.as_ref()?;
        let mut paths = Vec::new();
        hierarchy::entity_paths(&doc.scene.entities, &mut Vec::new(), &mut paths);
        let ndc = Vec2::new(
            (point.x - self.viewport.left()) / self.viewport.width() * 2.0 - 1.0,
            1.0 - (point.y - self.viewport.top()) / self.viewport.height() * 2.0,
        );
        let inverse = self.view_projection().inverse();
        let near = inverse.project_point3(Vec3::new(ndc.x, ndc.y, 0.0));
        let far = inverse.project_point3(Vec3::new(ndc.x, ndc.y, 1.0));
        let direction = (far - near).normalize();
        let mut nearest: Option<(f32, Vec<usize>)> = None;
        let entities: Vec<_> = if self.live.is_some() {
            paths
                .into_iter()
                .filter_map(|path| {
                    let id = entity_at(&doc.scene.entities, &path)?
                        .script_id
                        .as_deref()
                        .and_then(EntityId::parse)?;
                    Some((path, id))
                })
                .collect()
        } else {
            paths
                .into_iter()
                .zip(self.world.allocator.alive_entity_ids())
                .collect()
        };
        for (path, id) in entities {
            if !self.world.is_active(&id) {
                continue;
            }
            let Some(transform) = self.world.world_transform(&id) else {
                continue;
            };
            let distance = if let Some(mesh) = self.world.mesh_renderers.get(&id.index) {
                let key = (mesh.mesh.clone(), mesh.scene.clone());
                if !self.mesh_cache.contains_key(&key)
                    && let Ok(data) = engine::renderer::load_mesh_scene(
                        &self.vfs,
                        &mesh.mesh,
                        mesh.scene.as_deref(),
                    )
                {
                    self.mesh_cache.insert(key.clone(), data);
                }
                let Some(mesh) = self.mesh_cache.get(&key) else {
                    continue;
                };
                let model = matrix(&transform);
                if model.determinant().abs() < 1e-8 {
                    continue;
                }
                let local = model.inverse();
                let origin = local.transform_point3(near);
                let ray = local.transform_vector3(direction);
                mesh.indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter_map(|indices| {
                        triangle(
                            origin,
                            ray,
                            Vec3::from(mesh.vertices[indices[0] as usize].position),
                            Vec3::from(mesh.vertices[indices[1] as usize].position),
                            Vec3::from(mesh.vertices[indices[2] as usize].position),
                        )
                    })
                    .min_by(f32::total_cmp)
            } else if self.origins_visible() || self.world.camera_components.contains_key(&id.index)
            {
                self.screen_point(Vec3::from(transform.position))
                    .filter(|screen| screen.distance(point) < 11.0)
                    .map(|_| near.distance(Vec3::from(transform.position)))
            } else {
                None
            };
            if let Some(distance) = distance
                && nearest.as_ref().is_none_or(|(old, _)| distance < *old)
            {
                nearest = Some((distance, path));
            }
        }
        nearest.map(|(_, path)| path)
    }
    fn begin_drag(&mut self, start: egui::Pos2) -> anyhow::Result<()> {
        let Some(axis) = self.handle_at(start) else {
            return Ok(());
        };
        self.commit_inspector()?;
        let id = self.selected_id().context("select an entity")?;
        let world = self.edit_pose().context("entity transform")?;
        let baseline = self
            .world
            .transforms
            .get(&id.index)
            .cloned()
            .unwrap_or_default();
        let parent = self
            .world
            .get_parent(&id)
            .and_then(|id| self.world.world_transform(&id))
            .unwrap_or_default();
        let (baseline, parent) = if self.component_handle.is_some() {
            (world.clone(), Transform::default())
        } else {
            (baseline, parent)
        };
        let normal = Quat::from_array(world.rotation) * [Vec3::X, Vec3::Y, Vec3::Z][axis.min(2)];
        let origin = Vec3::from(world.position);
        let plane_vector = self.rotation_vector(start, origin, normal);
        let start_vector = plane_vector
            .or_else(|| {
                self.ring_world(axis.min(2))?
                    .into_iter()
                    .filter_map(|p| {
                        self.screen_point(p)
                            .map(|screen| (p, screen.distance(start)))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .and_then(|(p, _)| (p - origin).try_normalize())
            })
            .unwrap_or(Vec3::Y);
        let radius = (self.camera_position().distance(origin) * 0.13).max(0.1);
        let tangent = self
            .screen_point(
                origin + start_vector * radius + normal.cross(start_vector) * radius * 0.01,
            )
            .zip(self.screen_point(origin + start_vector * radius))
            .map(|(a, b)| (a - b) * 100.0)
            .unwrap_or(egui::vec2(50.0, -50.0));
        self.gizmo_drag = Some(Drag {
            start,
            axis,
            baseline,
            world,
            parent,
            checkpointed: false,
            start_vector,
            plane_rotation: plane_vector.is_some(),
            tangent,
            angle: 0.0,
            last_angle: 0.0,
        });
        Ok(())
    }
    fn update_drag(&mut self, position: egui::Pos2) -> anyhow::Result<()> {
        let Some(drag) = self.gizmo_drag.clone() else {
            return Ok(());
        };
        let step = self.snap.step(self.tool, self.ctx.input(|i| i.modifiers));
        let delta = position - drag.start;
        if delta.length() < 1.0 && !drag.checkpointed {
            return Ok(());
        }
        let mut value = drag.baseline.clone();
        let baseline_world = Vec3::from(drag.world.position);
        let pixels_per_unit = self.viewport.height()
            / (self.camera_position().distance(baseline_world).max(0.1) * 0.83);
        let axis = if drag.axis < 3 {
            Quat::from_array(drag.world.rotation) * [Vec3::X, Vec3::Y, Vec3::Z][drag.axis]
        } else {
            (self.camera_position() - self.target).normalize()
        };
        match self.tool {
            Tool::Move => {
                let movement = if drag.axis < 3 {
                    let center = self
                        .screen_point(baseline_world)
                        .context("gizmo behind camera")?;
                    let end = self
                        .screen_point(baseline_world + axis)
                        .context("axis behind camera")?;
                    let screen = end - center;
                    axis * quantize(delta.dot(screen) / screen.length_sq().max(1.0), step)
                } else {
                    let forward = (self.target - self.camera_position()).normalize();
                    let right = forward.cross(Vec3::Y).normalize();
                    let up = right.cross(forward);
                    right * quantize(delta.x / pixels_per_unit, step)
                        - up * quantize(delta.y / pixels_per_unit, step)
                };
                anyhow::ensure!(
                    Vec3::from(drag.parent.scale).abs().min_element() > 1e-6,
                    "parent scale must be nonzero"
                );
                value.position = matrix(&drag.parent)
                    .inverse()
                    .transform_point3(baseline_world + movement)
                    .to_array();
            }
            Tool::Rotate => {
                let raw = if drag.plane_rotation {
                    self.rotation_vector(position, baseline_world, axis)
                        .map(|vector| {
                            axis.dot(drag.start_vector.cross(vector))
                                .atan2(drag.start_vector.dot(vector))
                        })
                        .unwrap_or(drag.last_angle)
                } else {
                    delta.dot(drag.tangent) / drag.tangent.length_sq().max(1.0)
                };
                let angle = if drag.plane_rotation {
                    drag.angle
                        + (raw - drag.last_angle + std::f32::consts::PI)
                            .rem_euclid(std::f32::consts::TAU)
                        - std::f32::consts::PI
                } else {
                    raw
                };
                let rotation =
                    Quat::from_axis_angle(axis, quantize(angle.to_degrees(), step).to_radians())
                        * Quat::from_array(drag.world.rotation);
                value.rotation = (Quat::from_array(drag.parent.rotation).inverse() * rotation)
                    .normalize()
                    .to_array();
                if let Some(drag) = self.gizmo_drag.as_mut() {
                    drag.angle = angle;
                    drag.last_angle = raw;
                }
            }
            Tool::Scale => {
                let factor = (1.0 + quantize(((delta.x - delta.y) * 0.01).exp() - 1.0, step))
                    .clamp(0.001, 100.0);
                if drag.axis < 3 {
                    value.scale[drag.axis] = drag.baseline.scale[drag.axis] * factor;
                } else {
                    value.scale = drag.baseline.scale.map(|value| value * factor);
                }
            }
            Tool::Select => return Ok(()),
        }
        let checkpoint = !drag.checkpointed;
        if self.component_handle.is_some() {
            self.apply_handle_pose(&value, checkpoint)?;
            if let Some(drag) = self.gizmo_drag.as_mut() {
                drag.checkpointed = true;
            }
            return Ok(());
        }
        if self.live.is_none()
            && !self.preview_dirty
            && self
                .selected_id()
                .and_then(|id| self.world.transforms.get(&id.index))
                == Some(&value)
        {
            return Ok(());
        }
        let data = serde_json::to_value(&value)?;
        self.write_transform(value, data, checkpoint)?;
        if let Some(drag) = self.gizmo_drag.as_mut() {
            drag.checkpointed = true;
        }
        Ok(())
    }
    fn viewport_tools(&mut self, ui: &mut egui::Ui) {
        let rect = self.viewport;
        let readonly = self.scene_readonly();
        let panel = egui::Frame::new()
            .fill(egui::Color32::from_rgba_unmultiplied(25, 33, 45, 248))
            .corner_radius(8)
            .inner_margin(4.);
        egui::Area::new(egui::Id::new("tools"))
            .fixed_pos(rect.left_top() + egui::vec2(12., 12.))
            .movable(false)
            .show(ui.ctx(), |ui| {
                panel.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    for (i, (tool, label)) in [
                        (Tool::Select, "Select (Q)"),
                        (Tool::Move, "Move (W)"),
                        (Tool::Rotate, "Rotate (E)"),
                        (Tool::Scale, "Scale (R)"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if readonly && i > 0 {
                            continue;
                        }
                        let (r, res) =
                            ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::click());
                        if res.clicked()
                            && (tool != Tool::Scale
                                || self.component_handle.is_none_or(|h| {
                                    h == super::component_handles::ComponentHandle::Collider
                                }))
                        {
                            self.tool = tool;
                        }
                        let active = self.tool == tool;
                        let p = ui.painter();
                        if active || res.hovered() {
                            p.rect_filled(
                                r,
                                5.,
                                if active {
                                    studio::BLUE
                                } else {
                                    egui::Color32::from_gray(60)
                                },
                            );
                        }
                        let c = r.center();
                        let line = egui::Stroke::new(
                            1.3_f32,
                            if active {
                                egui::Color32::from_rgb(15, 34, 52)
                            } else {
                                egui::Color32::from_gray(229)
                            },
                        );
                        let pt = |x, y| c + egui::vec2(x, y);
                        match tool {
                            Tool::Select => {
                                p.add(egui::Shape::line(
                                    vec![
                                        pt(-6., -7.),
                                        pt(7., -1.),
                                        pt(2., 1.),
                                        pt(5., 6.),
                                        pt(2., 7.),
                                        pt(-1., 2.),
                                        pt(-4., 5.),
                                        pt(-6., -7.),
                                    ],
                                    line,
                                ));
                            }
                            Tool::Move => {
                                for v in
                                    [egui::Vec2::X, egui::Vec2::Y, -egui::Vec2::X, -egui::Vec2::Y]
                                {
                                    let a = c + v * 7.;
                                    p.line_segment([c, a], line);
                                    p.add(egui::Shape::line(
                                        vec![
                                            a - v * 3. + v.rot90() * 3.,
                                            a,
                                            a - v * 3. - v.rot90() * 3.,
                                        ],
                                        line,
                                    ));
                                }
                            }
                            Tool::Rotate => {
                                p.circle_stroke(c, 6., line);
                                p.add(egui::Shape::line(
                                    vec![pt(-2., -9.), pt(2., -6.), pt(-2., -3.)],
                                    line,
                                ));
                            }
                            Tool::Scale => {
                                p.rect_stroke(
                                    egui::Rect::from_center_size(c, egui::Vec2::splat(12.)),
                                    1.,
                                    line,
                                    egui::StrokeKind::Middle,
                                );
                                p.line_segment([pt(-3., 3.), pt(7., -7.)], line);
                            }
                        }
                        res.on_hover_text(label);
                    }
                    let (r, button) =
                        ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::click());
                    if button.hovered() {
                        ui.painter()
                            .rect_filled(r, 5., egui::Color32::from_gray(60));
                    }
                    for x in [-1., 1.] {
                        for y in [-1., 1.] {
                            let p = r.center() + egui::vec2(x * 6., y * 6.);
                            ui.painter().add(egui::Shape::line(
                                vec![p - egui::vec2(x * 4., 0.), p, p - egui::vec2(0., y * 4.)],
                                egui::Stroke::new(1.4_f32, egui::Color32::WHITE),
                            ));
                        }
                    }
                    if button.on_hover_text("Frame selection (F)").clicked() {
                        self.frame_selected();
                    }
                });
            });
        egui::Area::new(egui::Id::new("view_controls"))
            .fixed_pos(egui::pos2(
                (rect.right() - 155.).max(rect.left()),
                rect.top() + 12.,
            ))
            .movable(false)
            .show(ui.ctx(), |ui| {
                panel.show(ui, |ui| {
                    ui.menu_button(
                        if self.preview_camera.is_some() {
                            "Camera   ▼"
                        } else {
                            "Perspective   ▼"
                        },
                        |ui| {
                            for (label, angles) in [
                                ("Perspective", [0.6, 0.64]),
                                ("Front", [0., 0.]),
                                ("Top", [0., 1.56]),
                                ("Side", [1.57, 0.]),
                            ] {
                                if ui.button(label).clicked() {
                                    self.orbit = angles;
                                    self.preview_camera = None;
                                    ui.close()
                                }
                            }
                            if !readonly {
                                ui.separator();
                                ui.checkbox(&mut self.snap.enabled, "Snap");
                                let value = match self.tool {
                                    Tool::Rotate => &mut self.snap.rotate,
                                    Tool::Scale => &mut self.snap.scale,
                                    _ => &mut self.snap.move_units,
                                };
                                ui.add(
                                    egui::DragValue::new(value)
                                        .range(0.001..=10000.)
                                        .speed(0.01),
                                );
                            }
                        },
                    );
                });
            });
    }
    pub(super) fn viewport_ui(&mut self, ui: &mut egui::Ui) {
        if self.has_dialog() {
            ui.disable();
        }
        let mut start_flight = false;
        ui.horizontal(|ui| {
            ui.add_space(7.0);
            if self.studio.tabs.is_empty() || self.player.is_some() || self.live.is_some() {
                let (r, _) = ui.allocate_exact_size(egui::vec2(15., 40.), egui::Sense::hover());
                studio::cube(ui, r.center(), 7., studio::DIM);
                let name = self
                    .document
                    .as_ref()
                    .and_then(|d| d.path.file_stem())
                    .and_then(|s| s.to_str())
                    .unwrap_or("Scene");
                if studio::tab(ui, name, self.view == live::View::Scene) {
                    self.view = live::View::Scene;
                }
            }
            if self.view==live::View::Scene {
                start_flight=ui.selectable_label(self.flight.active(),"Fly (F6)").on_hover_text("Capture mouse and fly with WASD. Q/E down/up, wheel speed, Shift fast, Ctrl slow, Esc exit.").clicked();
            }
            if self.view==live::View::Scene && !self.scene_readonly(){
                let mut visible=self.origins_visible();
                if ui.toggle_value(&mut visible,"Origins").on_hover_text("Show entity pivots and pick empty objects. Hidden by default in large scenes.").changed(){
                    self.show_origins=Some(visible);
                }
            }
            ui.toggle_value(&mut self.hide_game_ui, "Hide UI")
                .on_hover_text("Hide game screen panels in this viewport only");
            self.lighting_menu(ui);
            if let Some(renderer)=self.renderer.as_mut() {
                let stats=renderer.timings.lighting;
                ui.toggle_value(&mut renderer.debug_lights,"Light density")
                    .on_hover_text("Clustered shaders show nearby light counts. Dark is empty, green is light, red is dense.");
                if renderer.debug_lights {
                    ui.weak(format!("{}/{} lights · {} max/tile · {:.2} ms",stats.visible,stats.active,stats.max_tile_lights,stats.prepare_ms));
                }
                if stats.overflow>0 {
                    ui.colored_label(egui::Color32::from_rgb(255,154,84),format!("{} lights over budget",stats.overflow));
                }
            }
            if self.preview_camera.is_some() {
                if ui.button("Exit camera view").clicked() {
                    self.preview_camera = None;
                }
            } else if let Some(id) = self.selected_id()
                && self.world.camera_components.contains_key(&id.index)
                && ui.button("Look through camera").clicked()
            {
                self.preview_camera = Some(id);
            }
            if self.player.is_some() {
                let mut paused = self.view == live::View::Paused;
                if ui.toggle_value(&mut paused, "Pause viewport")
                    .on_hover_text("Free GPU time for the game while keeping the live inspector available.")
                    .clicked() {
                    self.view = if paused {live::View::Paused}else{live::View::Scene};
                }
            }
            if self.scene_readonly() && self.live.is_none() {
                self.preview_buttons(ui); ui.weak("Read only");
            }else if self.document.as_ref().is_some_and(|d|d.patch.is_some()){ui.strong("Scene patch");if ui.button("Save patch").clicked(){let r=self.action(Action::Save);self.report(r);}
            }
            if self.live.is_some() {
                ui.colored_label(
                    egui::Color32::from_rgb(242, 188, 94),
                    "LIVE · edits are temporary",
                );
            }
        });
        if self.view == live::View::Paused && self.player.is_some() {
            ui.horizontal(|ui| {
                ui.weak("Viewport paused. Live edits still apply to the game.");
                if ui.button("Resume viewport").clicked() {
                    self.view = live::View::Scene;
                }
            });
            ui.separator();
            self.viewport = ui.available_rect_before_wrap();
            ui.allocate_rect(self.viewport, egui::Sense::hover());
            return;
        }
        let read_only = self.scene_readonly();
        if let Some(handle) = self.component_handle {
            ui.horizontal(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(86, 229, 221),
                    match handle {
                        super::component_handles::ComponentHandle::Collider => {
                            "Editing collider shape"
                        }
                        super::component_handles::ComponentHandle::JointA => {
                            "Editing joint owner anchor"
                        }
                        super::component_handles::ComponentHandle::JointB => {
                            "Editing joint connected anchor"
                        }
                    },
                );
                if ui.button("Done (Esc)").clicked() {
                    self.component_handle = None;
                }
            });
        }
        ui.separator();
        self.viewport = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(self.viewport, egui::Sense::click_and_drag());
        if self.document.is_none() && read_only {
            self.viewport = egui::Rect::NOTHING;
            ui.painter().text(
                response.rect.center(),
                egui::Align2::CENTER_CENTER,
                "Choose Play to select a test game, or open a file below.",
                egui::FontId::proportional(15.),
                studio::DIM,
            );
            return;
        }
        if !self.flight.active()
            && !self.input_blocked()
            && !self.live_waiting()
            && (start_flight
                || (response.hovered()
                    && !ui.ctx().wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::F6))))
        {
            let result = self.begin_flight();
            self.report(result);
        }
        if self.flight.active() {
            self.flight_overlay(ui);
            return;
        }
        self.viewport_tools(ui);
        ui.set_clip_rect(ui.clip_rect().intersect(self.viewport));
        let ctx = ui.ctx().clone();
        if self.input_blocked() || self.live_waiting() {
            self.viewport_overlay(ui);
            self.draw_component_handle(ui);
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.component_handle = None;
        }
        if response.hovered() && !ctx.wants_keyboard_input() && ctx.input(|i| i.modifiers.is_none())
        {
            for (key, tool) in [
                (egui::Key::Q, Tool::Select),
                (egui::Key::W, Tool::Move),
                (egui::Key::E, Tool::Rotate),
                (egui::Key::R, Tool::Scale),
            ] {
                if !read_only
                    && ctx.input(|input| input.key_pressed(key))
                    && (tool != Tool::Scale
                        || self.component_handle.is_none_or(|h| {
                            h == super::component_handles::ComponentHandle::Collider
                        }))
                {
                    self.tool = tool;
                }
            }
            if ctx.input(|input| input.key_pressed(egui::Key::F)) {
                self.frame_selected();
            }
        }
        if response.dragged_by(egui::PointerButton::Secondary) {
            let delta = ctx.input(|input| input.pointer.delta());
            self.orbit[0] -= delta.x * 0.006;
            self.orbit[1] = (self.orbit[1] + delta.y * 0.006).clamp(-1.5, 1.5);
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            let delta = ctx.input(|input| input.pointer.delta());
            let forward = (self.target - self.camera_position()).normalize();
            let right = forward.cross(Vec3::Y).normalize();
            let up = right.cross(forward);
            self.target += (-right * delta.x + up * delta.y) * self.distance * 0.002;
        }
        if response.hovered() {
            self.distance = (self.distance
                * (-ctx.input(|input| input.smooth_scroll_delta.y) * 0.002).exp())
            .clamp(0.1, 10000.0);
        }
        let (press, release, position, down) = ctx.input(|input| {
            let mut press = None;
            let mut release = None;
            for event in &input.events {
                if let egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } = event
                {
                    if *pressed {
                        press = Some(*pos);
                    } else {
                        release = Some(*pos);
                    }
                }
            }
            (
                press,
                release,
                input.pointer.hover_pos(),
                input.pointer.primary_down(),
            )
        });
        if let Some(start) = press.filter(|point| self.viewport.contains(*point))
            && ctx.layer_id_at(start) == Some(ui.layer_id())
        {
            self.viewport_press = Some(start);
            if !read_only {
                let result = self.begin_drag(start);
                self.report(result);
            }
        }
        if self.gizmo_drag.is_some()
            && let Some(position) = position
        {
            let result = self.update_drag(position);
            self.report(result);
        }
        if let Some(end) = release {
            if self.gizmo_drag.is_none()
                && self
                    .viewport_press
                    .is_some_and(|start| start.distance(end) < 6.0)
                && self.viewport.contains(end)
            {
                let path = self.pick(end).unwrap_or_default();
                if read_only {
                    self.studio.tab = 0;
                }
                let result = self.select(path);
                self.report(result);
            }
            self.gizmo_drag = None;
            self.viewport_press = None;
        } else if !down {
            self.gizmo_drag = None;
            self.viewport_press = None;
        }
        ui.set_clip_rect(ui.clip_rect().intersect(self.viewport));
        self.viewport_overlay(ui);
        if read_only {
            return;
        }
        self.draw_component_handle(ui);
        let hovered = self.gizmo_drag.as_ref().map(|d| d.axis).or_else(|| {
            ctx.pointer_hover_pos()
                .filter(|p| self.viewport.contains(*p))
                .and_then(|p| self.handle_at(p))
        });
        if self.tool == Tool::Rotate {
            let painter = ui
                .painter()
                .with_clip_rect(self.viewport.intersect(ui.clip_rect()));
            for axis in 0..3 {
                let color = [
                    egui::Color32::from_rgb(238, 96, 100),
                    egui::Color32::from_rgb(108, 222, 137),
                    egui::Color32::from_rgb(103, 158, 255),
                ][axis];
                for points in self.ring_segments(axis) {
                    painter.line_segment(
                        points,
                        egui::Stroke::new(
                            if hovered == Some(axis) {
                                4.0_f32
                            } else {
                                2.5_f32
                            },
                            color,
                        ),
                    );
                }
            }
            return;
        }
        if self.tool != Tool::Select
            && let Some((center, axes)) = self.axes()
        {
            for (index, (end, _)) in axes.iter().enumerate() {
                let highlighted = hovered == Some(index);
                let end = if highlighted {
                    center + (*end - center) * 1.07
                } else {
                    *end
                };
                let color = [
                    egui::Color32::from_rgb(238, 96, 100),
                    egui::Color32::from_rgb(108, 222, 137),
                    egui::Color32::from_rgb(103, 158, 255),
                ][index];
                ui.painter().line_segment(
                    [center, end],
                    egui::Stroke::new(if highlighted { 5.0_f32 } else { 3.0_f32 }, color),
                );
                if self.tool == Tool::Scale {
                    ui.painter().rect_filled(
                        egui::Rect::from_center_size(
                            end,
                            egui::Vec2::splat(if highlighted { 12.0 } else { 9.0 }),
                        ),
                        1.0,
                        color,
                    );
                } else {
                    ui.painter()
                        .circle_filled(end, if highlighted { 8.0 } else { 5.0 }, color);
                }
            }
            ui.painter().rect_filled(
                egui::Rect::from_center_size(center, egui::vec2(10.0, 10.0)),
                2.0,
                egui::Color32::WHITE,
            );
            if self.tool == Tool::Rotate {
                ui.painter().circle_stroke(
                    center,
                    30.0,
                    egui::Stroke::new(1.0_f32, egui::Color32::GRAY),
                );
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Drag {
    start: egui::Pos2,
    pub(super) axis: usize,
    baseline: Transform,
    world: Transform,
    parent: Transform,
    checkpointed: bool,
    start_vector: Vec3,
    plane_rotation: bool,
    tangent: egui::Vec2,
    angle: f32,
    last_angle: f32,
}
fn triangle(origin: Vec3, direction: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = direction.cross(e2);
    let determinant = e1.dot(p);
    if determinant.abs() < 1e-7 {
        return None;
    }
    let inverse = 1.0 / determinant;
    let offset = origin - a;
    let u = offset.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = offset.cross(e1);
    let v = direction.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = e2.dot(q) * inverse;
    (distance > 0.0).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patched_drag_updates_only_the_moved_branch_and_saves_once() -> anyhow::Result<()> {
        use std::fs;
        let root = std::env::temp_dir().join(format!(
            "whatever-drag-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        let base = serde_json::to_vec(&serde_json::json!({"version":1,"entities":[
            {"name":"Outside","components":{"core:transform":Transform::default()}},
            {"children":[{"name":"Sibling"},{"script_id":"group","children":[
                {"name":"Child","components":{"core:transform":Transform{
                    position:[1.,0.,0.],..Default::default()
                }}}
            ]}]}
        ]}))?;
        let path = engine::mods::begin_patch(&root, "json", "core://scenes/test.wscene", &base)?;
        let disk = fs::read(&path)?;
        let mut editor = Editor::new(None, None);
        let doc = Document::open_patch(&path, base.clone())?;
        doc.scene.instantiate(&mut editor.world)?;
        editor.document = Some(doc);
        editor.preview_dirty = false;
        editor.select(vec![1, 1])?;
        let id = editor.selected_id().context("group")?;
        let child = editor.world.get_children(&id)[0];
        let outside = editor.world.root_order[0];
        editor.viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000., 700.));
        editor.tool = Tool::Move;
        let start = editor.axes().context("axes")?.0;
        editor.begin_drag(start)?;
        for step in 1..=12 {
            editor.update_drag(start + egui::vec2(5. * step as f32, 0.))?;
            assert!(!editor.preview_dirty);
            let scene = &editor.document.as_ref().context("doc")?.scene;
            let position = crate::document::world_transform(scene, &[1, 1, 0])?;
            assert_eq!(editor.world.world_transform(&child), Some(position));
            assert_eq!(
                editor.world.world_transform(&outside),
                Some(Transform::default())
            );
        }
        editor.gizmo_drag = None;
        assert_eq!(fs::read(&path)?, disk);
        let doc = editor.document.as_mut().context("doc")?;
        assert!(doc.dirty && doc.live_before.is_none());
        let moved = crate::document::world_transform(&doc.scene, &[1, 1])?;
        assert_ne!(moved, Transform::default());
        doc.undo();
        assert!(
            !doc.scene.entities[1].children[1]
                .components
                .contains_key("core:transform")
        );
        doc.redo();
        assert_eq!(
            crate::document::world_transform(&doc.scene, &[1, 1])?,
            moved
        );
        editor
            .inspector_entity
            .as_mut()
            .context("draft")?
            .components
            .get_mut("core:transform")
            .context("transform")?["position"][1] = serde_json::json!(4.);
        editor.inspector_dirty = true;
        editor.commit_inspector()?;
        assert!(!editor.preview_dirty);
        assert_eq!(
            editor
                .world
                .world_transform(&child)
                .context("child")?
                .position[1],
            4.
        );
        editor.document.as_mut().context("doc")?.save()?;
        let saved = Document::open_patch(&path, base)?;
        assert_eq!(
            crate::document::world_transform(&saved.scene, &[1, 1, 0])?.position[1],
            4.
        );
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    fn rotated_editor() -> Editor {
        let mut editor = Editor::new(None, None);
        let parent = Transform {
            position: [0.0, 0.0, 0.0],
            rotation: Quat::from_rotation_y(0.7).to_array(),
            scale: [1.0, 1.0, 1.0],
        };
        let child = Transform {
            position: [0.0, 0.0, 0.0],
            rotation: Quat::from_rotation_z(0.9).to_array(),
            scale: [1.0, 1.0, 1.0],
        };
        let scene=SceneDocument::parse(&serde_json::to_vec(&serde_json::json!({"version":1,"entities":[{"components":{"core:transform":parent},"children":[{"components":{"core:transform":child}}]}]})).expect("JSON")).expect("scene");
        scene.instantiate(&mut editor.world).expect("world");
        editor.document = Some(Document::live(scene));
        editor.document.as_mut().expect("doc").selected = vec![0, 0];
        editor.viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
        editor
    }
    #[test]
    fn every_transform_tool_uses_the_objects_rotated_world_axes() {
        let mut editor = rotated_editor();
        let rotation = Quat::from_rotation_y(0.7) * Quat::from_rotation_z(0.9);
        for tool in [Tool::Move, Tool::Rotate, Tool::Scale] {
            editor.tool = tool;
            let (_, axes) = editor.axes().expect("axes");
            for (index, (_, direction)) in axes.iter().enumerate() {
                assert!(direction.distance(rotation * [Vec3::X, Vec3::Y, Vec3::Z][index]) < 1e-5);
            }
        }
    }
    #[test]
    fn rotated_move_drag_changes_position_along_the_displayed_axis() {
        let mut editor = rotated_editor();
        editor.tool = Tool::Move;
        let (center, axes) = editor.axes().expect("axes");
        let axis = 1;
        let start = center + (axes[axis].0 - center) * 0.8;
        editor.begin_drag(start).expect("start");
        assert_eq!(editor.gizmo_drag.as_ref().expect("drag").axis, axis);
        let before = Vec3::from(editor.edit_pose().expect("pose").position);
        editor
            .update_drag(start + (axes[axis].0 - center).normalized() * 40.0)
            .expect("drag");
        let movement = Vec3::from(editor.edit_pose().expect("pose").position) - before;
        assert!(movement.length() > 0.01);
        assert!(movement.normalize().dot(axes[axis].1) > 0.999);
    }
    #[test]
    fn rotation_ring_samples_lie_in_the_plane_of_the_rotated_axis() {
        let mut editor = rotated_editor();
        editor.tool = Tool::Rotate;
        let transform = editor.edit_pose().expect("pose");
        let q = Quat::from_array(transform.rotation);
        let origin = Vec3::from(transform.position);
        for axis in 0..3 {
            let normal = q * [Vec3::X, Vec3::Y, Vec3::Z][axis];
            for point in editor.ring_world(axis).expect("ring") {
                assert!((point - origin).dot(normal).abs() < 1e-4);
            }
        }
    }
    #[test]
    fn welcome_and_returning_home_have_no_scene_viewport() {
        let mut editor = Editor::new(None, None);
        let ctx = editor.ctx.clone();
        for previous_viewport in [
            egui::Rect::NOTHING,
            egui::Rect::from_min_max(egui::pos2(200.0, 100.0), egui::pos2(900.0, 600.0)),
        ] {
            editor.viewport = previous_viewport;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ctx| editor.ui(ctx),
            );
            assert!(physical_viewport(editor.viewport, 1.0, [1200, 800]).is_none());
        }
    }
    #[test]
    fn scene_rectangles_are_finite_nonempty_and_clipped_to_the_surface() {
        let rect = egui::Rect::from_min_max(egui::pos2(-10.0, 20.0), egui::pos2(500.0, 300.0));
        assert_eq!(
            physical_viewport(rect, 2.0, [800, 500]),
            Some([0, 40, 800, 460])
        );
        for rect in [
            egui::Rect::NOTHING,
            egui::Rect::EVERYTHING,
            egui::Rect::ZERO,
            egui::Rect::from_min_size(egui::pos2(800.0, 500.0), egui::vec2(100.0, 100.0)),
        ] {
            assert!(physical_viewport(rect, 1.0, [800, 500]).is_none());
        }
        for ppp in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(physical_viewport(rect, ppp, [800, 500]).is_none());
        }
        assert!(physical_viewport(rect, 1.0, [0, 0]).is_none());
    }
    #[test]
    fn snapping_supports_free_manual_and_all_modifier_combinations() {
        let mut snap = Snap::default();
        let mut modifiers = egui::Modifiers::default();
        assert_eq!(snap.step(Tool::Move, modifiers), 0.0);
        snap.enabled = true;
        snap.move_units = 2.0;
        assert_eq!(snap.step(Tool::Move, modifiers), 2.0);
        for (mask, step) in [1.0, 0.5, 0.25, 0.1, 0.05, 0.01, 0.001]
            .into_iter()
            .enumerate()
        {
            let mask = mask + 1;
            modifiers.shift = mask & 1 != 0;
            modifiers.ctrl = mask & 2 != 0;
            modifiers.alt = mask & 4 != 0;
            assert_eq!(snap.step(Tool::Move, modifiers), step);
            assert!(snap.step(Tool::Rotate, modifiers) > 0.0);
            assert!(snap.step(Tool::Scale, modifiers) > 0.0);
        }
        assert!((quantize(-0.34, 0.1) + 0.3).abs() < 1e-6);
        assert_eq!(quantize(0.34, 0.0), 0.34);
    }
    #[test]
    fn picking_uses_triangle_surfaces_and_preserves_world_ray_distance_under_scaling() {
        let t = Transform {
            position: [2.0, 0.0, 0.0],
            scale: [2.0, 3.0, 4.0],
            ..Default::default()
        };
        let inverse = matrix(&t).inverse();
        let origin = inverse.transform_point3(Vec3::new(2.0, 0.0, 10.0));
        let direction = inverse.transform_vector3(-Vec3::Z);
        let hit = triangle(
            origin,
            direction,
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .expect("surface hit");
        assert!((hit - 10.0).abs() < 0.001);
        assert!(
            triangle(
                Vec3::new(5.0, 5.0, 10.0),
                -Vec3::Z,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y
            )
            .is_none()
        );
    }
}
