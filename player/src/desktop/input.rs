use std::collections::HashSet;
use whatever_engine::script::ipc::{InputMode, PointerInput, TouchInput, TouchPhase};
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

pub fn contact(touch: winit::event::Touch, height: u32, contacts: &[TouchInput]) -> TouchInput {
    use winit::event::TouchPhase as Phase;
    let id = touch.id as i32;
    let phase = match touch.phase {
        Phase::Started => TouchPhase::Began,
        Phase::Moved => TouchPhase::Moved,
        Phase::Ended => TouchPhase::Ended,
        Phase::Cancelled => TouchPhase::Cancelled,
    };
    let scale = 720. / height.max(1) as f32;
    let position = [
        touch.location.x as f32 * scale,
        touch.location.y as f32 * scale,
    ];
    let previous = contacts
        .iter()
        .rev()
        .find(|c| c.id == id && phase != TouchPhase::Began)
        .map_or(position, |c| c.position);
    TouchInput {
        id,
        phase,
        position,
        delta: [position[0] - previous[0], position[1] - previous[1]],
        pressure: touch
            .force
            .map_or(1., |force| force.normalized().clamp(0., 1.) as f32),
        // winit does not distinguish a stylus from a finger here.
        pen: false,
    }
}

pub struct InputState {
    pub keys_pressed: HashSet<KeyCode>,
    pub mouse_delta: (f32, f32),
    pub mouse_captured: bool,
    pub mode: InputMode,
    pub pointer: PointerInput,
    pub mouse_buttons: HashSet<MouseButton>,
    pub mouse_buttons_pressed: HashSet<MouseButton>,
    pub mouse_buttons_released: HashSet<MouseButton>,
}

impl InputState {
    pub fn new() -> Self {
        InputState {
            keys_pressed: HashSet::new(),
            mouse_delta: (0.0, 0.0),
            mouse_captured: false,
            mode: InputMode::Default,
            pointer: PointerInput::default(),
            mouse_buttons: HashSet::new(),
            mouse_buttons_pressed: HashSet::new(),
            mouse_buttons_released: HashSet::new(),
        }
    }

    pub fn pointing(&self) -> bool {
        matches!(self.mode, InputMode::Pointer | InputMode::Text)
    }

    pub fn sync_pointer(
        &mut self,
        sink: &mut Option<PointerInput>,
        width: u32,
        height: u32,
        enabled: bool,
    ) {
        let s = &mut self.pointer;
        if !enabled || height == 0 || !matches!(self.mode, InputMode::Pointer | InputMode::Text) {
            *sink = None;
            s.down = false;
            s.secondary = false;
            s.middle = false;
        } else {
            let p = sink.get_or_insert_with(Default::default);
            let scale = 720. / height as f32;
            p.x = s.x * scale;
            p.y = s.y * scale;
            p.width = width as f32 * scale;
            p.pixel_height = height;
            p.secondary = s.secondary;
            p.middle = s.middle;
            p.inside = s.inside;
            p.down = s.down;
            p.pressed |= s.pressed;
            p.released |= s.released;
            p.scroll += s.scroll;
            if p.text.len() + s.text.len() <= 4096 {
                p.text.push_str(&s.text);
            }
        }
        s.pressed = false;
        s.released = false;
        s.scroll = 0.;
        s.text.clear();
    }

    pub fn press(&mut self, key: KeyCode) {
        self.keys_pressed.insert(key);
    }

    pub fn release(&mut self, key: KeyCode) {
        self.keys_pressed.remove(&key);
    }

    pub fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        if self.pointing() {
            match button {
                MouseButton::Right => self.pointer.secondary = pressed,
                MouseButton::Middle => self.pointer.middle = pressed,
                _ => {}
            }
        }
        if self.pointing() && button == MouseButton::Left {
            self.pointer.pressed |= pressed && !self.pointer.down;
            self.pointer.released |= !pressed && self.pointer.down;
            self.pointer.down = pressed;
            return;
        }
        if pressed && self.mouse_captured {
            if self.mouse_buttons.insert(button) {
                self.mouse_buttons_pressed.insert(button);
            }
        } else if self.mouse_buttons.remove(&button) && self.mouse_captured {
            self.mouse_buttons_released.insert(button);
        }
    }

    pub fn clear_mouse_buttons(&mut self) {
        self.mouse_buttons.clear();
        self.mouse_buttons_pressed.clear();
        self.mouse_buttons_released.clear();
    }

    pub fn button_name(button: &MouseButton) -> String {
        match button {
            MouseButton::Other(number) => format!("Other{number}"),
            button => format!("{button:?}"),
        }
    }

    pub fn accumulate_mouse(&mut self, dx: f32, dy: f32) {
        if !self.mouse_captured {
            return;
        }
        self.mouse_delta.0 += dx;
        self.mouse_delta.1 += dy;
    }

    pub fn flush_mouse(&mut self) -> (f32, f32) {
        let delta = self.mouse_delta;
        self.mouse_delta = (0.0, 0.0);
        if self.mouse_captured {
            delta
        } else {
            (0.0, 0.0)
        }
    }
}

impl Default for InputState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn touch_motion_uses_pointer_space_and_keeps_pressure() {
        let mut touch = winit::event::Touch {
            device_id: winit::event::DeviceId::dummy(),
            phase: winit::event::TouchPhase::Started,
            location: winit::dpi::PhysicalPosition::new(200., 120.),
            force: Some(winit::event::Force::Normalized(0.35)),
            id: 8,
        };
        let first = contact(touch, 1440, &[]);
        assert_eq!(first.position, [100., 60.]);
        assert_eq!(first.pressure, 0.35);
        touch.location.x += 8.;
        touch.phase = winit::event::TouchPhase::Moved;
        assert_eq!(contact(touch, 1440, &[first]).delta, [4., 0.]);
    }
    #[test]
    fn pointer_mode_reports_secondary_buttons_and_physical_height() {
        let mut input = InputState::new();
        input.mode = InputMode::Pointer;
        input.mouse_button(MouseButton::Right, true);
        input.mouse_button(MouseButton::Middle, true);
        let mut p = None;
        input.sync_pointer(&mut p, 1920, 1080, true);
        assert!(
            p.as_ref()
                .is_some_and(|p| p.secondary && p.middle && p.pixel_height == 1080 && !p.down)
        );
        input.sync_pointer(&mut p, 1920, 1080, false);
        input.sync_pointer(&mut p, 1920, 1080, true);
        assert!(p.is_some_and(|p| !p.secondary && !p.middle));
    }

    #[test]
    fn quick_click_survives_release_but_capture_loss_discards_it() {
        let mut input = InputState::new();
        input.mouse_button(MouseButton::Left, true);
        assert!(input.mouse_buttons_pressed.is_empty());
        input.mouse_captured = true;
        input.mouse_button(MouseButton::Left, true);
        input.mouse_button(MouseButton::Left, false);
        assert!(input.mouse_buttons.is_empty());
        assert!(input.mouse_buttons_pressed.contains(&MouseButton::Left));
        assert!(input.mouse_buttons_released.contains(&MouseButton::Left));
        input.clear_mouse_buttons();
        assert!(input.mouse_buttons_pressed.is_empty());
        assert!(input.mouse_buttons_released.is_empty());
    }
    #[test]
    fn motion_requires_capture_and_does_not_leak_after_release() {
        let mut input = InputState::new();
        input.accumulate_mouse(20.0, 30.0);
        assert_eq!(input.flush_mouse(), (0.0, 0.0));
        input.mouse_captured = true;
        input.accumulate_mouse(2.0, 3.0);
        assert_eq!(input.flush_mouse(), (2.0, 3.0));
        input.accumulate_mouse(5.0, 6.0);
        input.mouse_captured = false;
        assert_eq!(input.flush_mouse(), (0.0, 0.0));
        input.mouse_captured = true;
        assert_eq!(input.flush_mouse(), (0.0, 0.0));
    }
}
