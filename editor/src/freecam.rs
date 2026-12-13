//! Relative viewport navigation. No changes to the authored scene camera.
use super::*;
use std::collections::HashSet;
use std::time::Instant;
use winit::{
    dpi::PhysicalPosition,
    keyboard::{KeyCode, PhysicalKey},
    window::CursorGrabMode,
};

#[derive(Default)]
pub(super) struct Flight {
    held: HashSet<KeyCode>,
    last: Option<Instant>,
    delta: [f32; 2],
    speed: f32,
    confined: bool,
}

fn forward(orbit: [f32; 2]) -> Vec3 {
    let (sy, cy) = orbit[0].sin_cos();
    let (sp, cp) = orbit[1].sin_cos();
    -Vec3::new(sy * cp, sp, cy * cp)
}

impl Flight {
    pub(super) fn active(&self) -> bool {
        self.last.is_some()
    }

    pub(super) fn look(&mut self, delta: (f64, f64)) {
        if self.active() {
            self.delta[0] += delta.0 as f32;
            self.delta[1] += delta.1 as f32;
        }
    }

    fn step(&mut self, orbit: &mut [f32; 2], target: &mut Vec3, distance: f32, dt: f32) {
        let eye = *target - forward(*orbit) * distance;
        let [dx, dy] = std::mem::take(&mut self.delta);
        orbit[0] -= dx * 0.0025;
        orbit[1] = (orbit[1] + dy * 0.0025).clamp(-1.553, 1.553);
        let direction = forward(*orbit);
        let right = direction.cross(Vec3::Y).normalize();
        use KeyCode::*;
        let key = |k| self.held.contains(&k);
        let axis = |a, b| f32::from(key(a)) - f32::from(key(b));
        let input =
            direction * axis(KeyW, KeyS) + right * axis(KeyD, KeyA) + Vec3::Y * axis(KeyE, KeyQ);
        let scale = if key(ShiftLeft) || key(ShiftRight) {
            4.
        } else if key(ControlLeft) || key(ControlRight) {
            0.2
        } else {
            1.
        };
        *target = eye
            + direction * distance
            + input.normalize_or_zero() * self.speed * scale * dt.min(0.08);
    }
}

impl Editor {
    pub(super) fn set_view_at(&mut self, values: &[String]) -> anyhow::Result<()> {
        let mut v = [0f32; 5];
        ensure!(values.len() == v.len(), "Expected position, yaw and pitch");
        for (src, out) in values.iter().zip(v.iter_mut()) {
            *out = src.parse()?;
            ensure!(out.is_finite(), "Invalid starting view");
        }
        self.orbit = [
            -v[3].rem_euclid(360.).to_radians(),
            -v[4].clamp(-89., 89.).to_radians(),
        ];
        self.distance = 6.;
        self.target = Vec3::new(v[0], v[1], v[2]) + forward(self.orbit) * self.distance;
        self.preview_camera = None;
        Ok(())
    }

    pub(super) fn begin_flight(&mut self) -> anyhow::Result<()> {
        ensure!(
            self.view == live::View::Scene && !self.input_blocked() && self.gizmo_drag.is_none(),
            "Return to the scene viewport first"
        );
        let window = self.window.as_ref().context("Scene window unavailable")?;
        let confined = window.set_cursor_grab(CursorGrabMode::Locked).is_err();
        if confined {
            window
                .set_cursor_grab(CursorGrabMode::Confined)
                .context("This desktop could not capture the pointer")?;
        }
        window.set_cursor_visible(false);
        if let Some((pose, _)) = self.scene_camera() {
            let direction = glam::Quat::from_array(pose.rotation) * Vec3::NEG_Z;
            self.orbit = [
                (-direction.x).atan2(-direction.z),
                (-direction.y).clamp(-1., 1.).asin().clamp(-1.553, 1.553),
            ];
            self.target = Vec3::from(pose.position) + forward(self.orbit) * self.distance;
        }
        self.preview_camera = None;
        self.flight = Flight {
            last: Some(Instant::now()),
            speed: if self.flight.speed > 0. {
                self.flight.speed
            } else {
                5.
            },
            confined,
            ..Default::default()
        };
        self.hierarchy_focused = false;
        self.hierarchy_press = None;
        self.dragging_entity = None;
        Ok(())
    }

    pub(super) fn end_flight(&mut self) {
        if self.flight.last.take().is_none() {
            return;
        }
        self.flight.held.clear();
        self.flight.delta = [0.; 2];
        if let Some(window) = &self.window {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
        }
    }

    pub(super) fn flight_event(&mut self, event: &WindowEvent) -> bool {
        if !self.flight.active() {
            return false;
        }
        match event {
            WindowEvent::Focused(false)
            | WindowEvent::CloseRequested
            | WindowEvent::DroppedFile(_)
            | WindowEvent::Occluded(true) => {
                self.end_flight();
                false
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.physical_key == PhysicalKey::Code(KeyCode::F6) && !event.state.is_pressed()
                {
                    return false;
                }
                if let PhysicalKey::Code(k) = event.physical_key {
                    if event.state.is_pressed() {
                        if matches!(k, KeyCode::Escape | KeyCode::F6) && !event.repeat {
                            self.end_flight();
                        } else {
                            self.flight.held.insert(k);
                        }
                    } else {
                        self.flight.held.remove(&k);
                    }
                }
                true
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => *y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 48.,
                };
                self.flight.speed = (self.flight.speed * 1.2f32.powf(lines)).clamp(0.25, 200.);
                true
            }
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. } => true,
            _ => false,
        }
    }

    pub(super) fn tick_flight(&mut self) {
        let Some(last) = self.flight.last else { return };
        if self.view != live::View::Scene
            || self.input_blocked()
            || self.studio.tabs.active()
            || !self.viewport.is_positive()
        {
            self.end_flight();
            return;
        }
        let now = Instant::now();
        self.flight.last = Some(now);
        self.flight.step(
            &mut self.orbit,
            &mut self.target,
            self.distance,
            now.duration_since(last).as_secs_f32(),
        );
        if let Some(window) = &self.window {
            window.set_cursor_visible(false);
            if self.flight.confined {
                let p = self.viewport.center() * self.ctx.pixels_per_point();
                let _ = window.set_cursor_position(PhysicalPosition::new(p.x, p.y));
            }
        }
    }

    pub(super) fn flight_overlay(&self, ui: &egui::Ui) {
        let mid = self.viewport.center();
        ui.painter().circle_filled(mid, 1.8, egui::Color32::WHITE);
        let rect = egui::Rect::from_center_size(
            self.viewport.center_bottom() - egui::vec2(0., 24.),
            egui::vec2(525., 28.),
        );
        ui.painter()
            .rect_filled(rect, 4., egui::Color32::from_black_alpha(192));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!(
                "Fly  ·  WASD   Q/E height   Shift fast   Ctrl slow   Wheel {:.1} m/s   Esc exit",
                self.flight.speed
            ),
            egui::FontId::proportional(13.),
            egui::Color32::WHITE,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launch_view_keeps_the_requested_eye() -> anyhow::Result<()> {
        let mut e = Editor::new(None, None);
        e.set_view_at(&["47", "2.1", "84", "0", "5"].map(str::to_owned))?;
        assert!(e.camera_position().distance(Vec3::new(47., 2.1, 84.)) < 0.0001);
        assert!(e.target.y > 2.1 && e.target.z < 84.);
        assert!(
            e.set_view_at(&["0", "0", "0", "NaN", "0"].map(str::to_owned))
                .is_err()
        );
        Ok(())
    }
    #[test]
    fn fly_rotates_in_place_and_diagonal_speed_is_normalised() {
        let mut f = Flight {
            speed: 5.,
            last: Some(Instant::now()),
            ..Default::default()
        };
        let mut orbit = [0., 0.];
        let mut target = Vec3::ZERO;
        let eye = target - forward(orbit) * 10.;
        f.look((100., -40.));
        f.step(&mut orbit, &mut target, 10., 0.02);
        let now = target - forward(orbit) * 10.;
        assert!(now.distance(eye) < 1e-5 && forward(orbit).x > 0. && forward(orbit).y > 0.);
        f.held
            .extend([KeyCode::KeyW, KeyCode::KeyD, KeyCode::ShiftLeft]);
        f.step(&mut orbit, &mut target, 10., 0.02);
        assert!(((target - forward(orbit) * 10.).distance(eye) - 0.4).abs() < 1e-5);
    }
    #[test]
    fn focus_loss_clears_input_and_ends_capture() {
        let mut e = Editor::new(None, None);
        e.flight.last = Some(Instant::now());
        e.flight.held.insert(KeyCode::KeyW);
        assert!(!e.flight_event(&WindowEvent::Focused(false)));
        assert!(!e.flight.active() && e.flight.held.is_empty());
    }
}
