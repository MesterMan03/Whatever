use std::collections::HashMap;
use whatever_engine::{
    runtime::SimulationHandle,
    script::ipc::{InputMode, TouchInput, TouchPhase, Viewport},
};
#[cfg(target_os = "android")]
use winit::platform::android::activity::{
    AndroidApp,
    input::{MotionAction, MotionEvent},
};

#[derive(Default)]
pub struct Contacts {
    #[cfg(target_os = "android")]
    scale: f32,
    width: f32,
    fingers: HashMap<u64, TouchInput>,
    primary: Option<u64>,
    pub mode: InputMode,
}

impl Contacts {
    #[cfg(target_os = "android")]
    pub fn resize(&mut self, sim: &SimulationHandle, app: &AndroidApp, width: u32, height: u32) {
        self.cancel(sim);
        let ratio = app.config().density().map_or(1., |dpi| dpi as f32 / 160.);
        self.scale = 720. / height.max(1) as f32;
        let mut view = Viewport::native(width, height, ratio, None);
        let rect = app.content_rect();
        if rect.right > rect.left && rect.bottom > rect.top {
            view.insets = [
                rect.top,
                width as i32 - rect.right,
                height as i32 - rect.bottom,
                rect.left,
            ]
            .map(|px| px.max(0) as f32 * self.scale);
        }
        self.set_viewport(sim, view);
    }
    pub fn set_viewport(&mut self, sim: &SimulationHandle, mut view: Viewport) {
        self.width = view.width;
        view.touch = true;
        view.mouse = false;
        view.keyboard = false;
        view.gamepad = true;
        view.haptics = false;
        view.microphone = false;
        if let Ok(mut input) = sim.shared.input.lock() {
            input.viewport = Some(view);
        }
    }

    pub fn cancel(&mut self, sim: &SimulationHandle) {
        if let Ok(mut input) = sim.shared.input.lock() {
            for (_, mut touch) in self.fingers.drain() {
                touch.phase = TouchPhase::Cancelled;
                touch.delta = [0.; 2];
                touch.pressure = 0.;
                input.push_touch(touch);
            }
            input.pointer = None;
        }
        self.primary = None;
    }

    #[cfg(target_os = "android")]
    pub fn touch(&mut self, sim: &SimulationHandle, event: &MotionEvent<'_>) {
        let phase = match event.action() {
            MotionAction::Down | MotionAction::PointerDown => TouchPhase::Began,
            MotionAction::Up | MotionAction::PointerUp => TouchPhase::Ended,
            MotionAction::Move => TouchPhase::Moved,
            MotionAction::Cancel => return self.cancel(sim),
            _ => return,
        };
        for p in event.pointers() {
            if phase == TouchPhase::Moved || p.pointer_index() == event.pointer_index() {
                self.contact(
                    sim,
                    p.pointer_id() as u64,
                    [p.x() * self.scale, p.y() * self.scale],
                    phase,
                    p.pressure(),
                );
            }
        }
    }
    pub fn contact(
        &mut self,
        sim: &SimulationHandle,
        id: u64,
        position: [f32; 2],
        phase: TouchPhase,
        pressure: f32,
    ) {
        let Ok(mut input) = sim.shared.input.lock() else {
            return;
        };
        let down = matches!(phase, TouchPhase::Began | TouchPhase::Moved);
        if phase == TouchPhase::Began {
            if self.fingers.is_empty() && matches!(self.mode, InputMode::Pointer | InputMode::Text)
            {
                self.primary = Some(id);
            }
        } else if !self.fingers.contains_key(&id) {
            return;
        }
        let [x, y] = self.fingers.get(&id).map_or(position, |t| t.position);
        let sample = TouchInput {
            id: id as i32,
            phase,
            position,
            delta: [position[0] - x, position[1] - y],
            pressure: if down { pressure.clamp(0., 1.) } else { 0. },
            pen: false,
        };
        if down {
            self.fingers.insert(id, sample.clone());
        } else {
            self.fingers.remove(&id);
        }
        input.push_touch(sample);
        if self.primary == Some(id) {
            let p = input.pointer.get_or_insert_with(Default::default);
            [p.x, p.y] = position;
            p.width = self.width;
            p.inside = phase != TouchPhase::Cancelled;
            p.down = down;
            p.pressed |= phase == TouchPhase::Began;
            p.released |= phase == TouchPhase::Ended;
            if !down {
                self.primary = None;
            }
        }
    }
}
