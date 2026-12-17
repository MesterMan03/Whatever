use std::collections::HashMap;
use whatever_engine::{
    runtime::SimulationHandle,
    script::ipc::{InputMode, TouchInput, TouchPhase, Viewport},
};
#[cfg(target_os = "android")]
use winit::{
    event::{Touch, TouchPhase as Phase},
    window::Window,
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
    pub fn resize(&mut self, sim: &SimulationHandle, window: &Window) {
        self.cancel(sim);
        let size = window.inner_size();
        let ratio = window.scale_factor() as f32;
        self.scale = 720. / size.height.max(1) as f32;
        let mut view = Viewport::native(size.width, size.height, ratio, None);
        {
            use winit::platform::android::WindowExtAndroid;
            let rect = window.content_rect();
            if rect.right > rect.left && rect.bottom > rect.top {
                view.insets = [
                    rect.top,
                    size.width as i32 - rect.right,
                    size.height as i32 - rect.bottom,
                    rect.left,
                ]
                .map(|px| px.max(0) as f32 * self.scale);
            }
        }
        self.set_viewport(sim, view);
    }
    pub fn set_viewport(&mut self, sim: &SimulationHandle, mut view: Viewport) {
        self.width = view.width;
        view.touch = true;
        view.mouse = false;
        view.keyboard = false;
        view.gamepad = false;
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
    pub fn touch(&mut self, sim: &SimulationHandle, touch: Touch) {
        let id = touch.id;
        let position = [
            touch.location.x as f32 * self.scale,
            touch.location.y as f32 * self.scale,
        ];
        let phase = match touch.phase {
            Phase::Started => TouchPhase::Began,
            Phase::Moved => TouchPhase::Moved,
            Phase::Ended => TouchPhase::Ended,
            Phase::Cancelled => TouchPhase::Cancelled,
        };
        self.contact(
            sim,
            id,
            position,
            phase,
            touch.force.map_or(1., |f| f.normalized() as f32),
        );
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
