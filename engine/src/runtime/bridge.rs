use super::{LoadedGame, simulation::Simulation};
use crate::{
    ecs::{EntityId, World},
    script::{
        RenderCommand,
        ipc::{EngineMessage, PointerInput, ScriptMessage, TouchInput, TouchPhase, Viewport},
    },
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::JoinHandle;
#[derive(Default)]
pub struct RuntimeInput {
    pub keys: Vec<String>,
    pub controllers: crate::gamepad::ControllerInput,
    pub mouse: (f32, f32),
    pub mouse_captured: bool,
    pub unfocused: bool,
    pub console_open: bool,
    pub pointer: Option<PointerInput>,
    pub viewport: Option<Viewport>,
    pub last_viewport: Option<Viewport>,
    pub touches: Vec<TouchInput>,
    pub mouse_buttons: Vec<String>,
    pub mouse_buttons_pressed: Vec<String>,
    pub mouse_buttons_released: Vec<String>,
}
type TickInput = (
    Vec<String>,
    (f32, f32),
    bool,
    Vec<String>,
    Vec<String>,
    crate::gamepad::ControllerInput,
    Vec<String>,
    Option<PointerInput>,
    bool,
    bool,
    Vec<TouchInput>,
    Option<Viewport>,
);
impl RuntimeInput {
    pub fn update_keys(&mut self, mut keys: Vec<String>) {
        keys.sort_unstable();
        for key in &keys {
            if !self.keys.contains(key) {
                self.controllers.keys_down.insert(key.clone());
            }
        }
        for key in &self.keys {
            if !keys.contains(key) {
                self.controllers.keys_up.insert(key.clone());
            }
        }
        self.keys = keys;
    }
    // A render frame can span zero or several ticks. Coalesce motion while
    // retaining ordered begin/end pairs, including taps between two ticks.
    pub fn push_touch(&mut self, touch: TouchInput) {
        if let Some(last) = self.touches.iter_mut().rev().find(|t| t.id == touch.id)
            && matches!(last.phase, TouchPhase::Stationary | TouchPhase::Moved)
        {
            let [x, y] = last.delta;
            *last = touch;
            last.delta[0] += x;
            last.delta[1] += y;
        } else {
            self.touches.push(touch);
        }
    }
    pub fn take_tick(&mut self) -> TickInput {
        // The SDK retains the most recent metrics. Avoid sending the same
        // metadata through every mod VM on every simulation step.
        let viewport = if self.viewport != self.last_viewport {
            self.last_viewport.clone_from(&self.viewport);
            self.viewport.clone()
        } else {
            None
        };
        let touches = std::mem::take(&mut self.touches);
        for touch in &touches {
            match touch.phase {
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    self.touches.retain(|t| t.id != touch.id)
                }
                _ => self.push_touch(TouchInput {
                    phase: TouchPhase::Stationary,
                    delta: [0.; 2],
                    ..touch.clone()
                }),
            }
        }
        let pointer = self.pointer.clone();
        if let Some(p) = &mut self.pointer {
            p.pressed = false;
            p.released = false;
            p.scroll = 0.;
            p.text.clear();
        }
        let mouse = std::mem::take(&mut self.mouse);
        let released = std::mem::take(&mut self.mouse_buttons_released);
        let pressed = std::mem::take(&mut self.mouse_buttons_pressed);
        (
            self.keys.clone(),
            if self.mouse_captured {
                mouse
            } else {
                (0.0, 0.0)
            },
            self.mouse_captured,
            if self.mouse_captured {
                self.mouse_buttons.clone()
            } else {
                vec![]
            },
            if self.mouse_captured { pressed } else { vec![] },
            self.controllers.take_tick(),
            if self.mouse_captured {
                released
            } else {
                vec![]
            },
            pointer,
            self.unfocused,
            self.console_open,
            touches,
            viewport,
        )
    }
}
pub enum RuntimeCommand {
    Focused(bool),
    Suspended(bool, Option<mpsc::Sender<()>>),
    Editor(super::editor::EditorControl),
    ConsoleInput(String),
    LoadScene {
        path: String,
        request_id: String,
    },
    Ready,
    Ipc {
        mod_id: String,
        message: Box<EngineMessage>,
    },
}
pub struct Presentation {
    pub tick_number: u64,
    pub world: World,
    pub motion: crate::presentation::MotionHistory,
    pub main_camera: Option<EntityId>,
    pub ticks_per_second: f32,
    pub editor_sequence: u64,
    pub render_cmds: std::collections::HashMap<(u8, u32), RenderCommand>,
    pub events: Vec<(String, ScriptMessage)>,
    pub client_commands: Vec<ScriptMessage>,
}
impl Presentation {
    pub fn merge(&mut self, newer: Self) {
        self.tick_number = newer.tick_number;
        self.world = newer.world;
        self.motion = newer.motion;
        self.main_camera = newer.main_camera;
        self.ticks_per_second = newer.ticks_per_second;
        self.editor_sequence = newer.editor_sequence;
        self.render_cmds.extend(newer.render_cmds);
        self.events.extend(newer.events);
        self.client_commands.extend(newer.client_commands);
    }
}
#[derive(Default)]
pub struct Shared {
    pub(super) script_vm: std::sync::OnceLock<crate::project::ScriptVm>,
    pub startup: super::StartupProgress,
    pub input: Mutex<RuntimeInput>,
    pub presentation: Mutex<Option<Presentation>>,
    pub stop: AtomicBool,
    pub frame_timings: Mutex<Option<super::FrameTimings>>,
    pub profiling: crate::profiler::TickQueue,
    pub editor_snapshot: Mutex<Option<std::sync::Weak<super::editor_transport::EditorMailbox>>>,
}
pub struct SimulationHandle {
    pub shared: Arc<Shared>,
    pub commands: mpsc::Sender<RuntimeCommand>,
    worker: Option<JoinHandle<anyhow::Result<()>>>,
}
impl SimulationHandle {
    pub fn script_vm_label(&self) -> &'static str {
        self.shared
            .script_vm
            .get()
            .map_or("Starting…", |vm| vm.label())
    }

    pub fn spawn(game: LoadedGame) -> anyhow::Result<Self> {
        Self::spawn_with_progress(game, Default::default())
    }
    pub fn spawn_with_progress(
        game: LoadedGame,
        startup: super::StartupProgress,
    ) -> anyhow::Result<Self> {
        let shared = Arc::new(Shared {
            startup,
            ..Default::default()
        });
        let (commands, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("whatever-simulation".into())
            .spawn(move || Simulation::new(game, worker_shared, rx)?.run())?;
        Ok(Self {
            shared,
            commands,
            worker: Some(worker),
        })
    }
    pub fn set_focused(&self, focused: bool) {
        let _ = self.commands.send(RuntimeCommand::Focused(focused));
    }
    pub fn set_suspended(&self, suspended: bool) {
        if suspended {
            let (done, wait) = mpsc::channel();
            if self
                .commands
                .send(RuntimeCommand::Suspended(true, Some(done)))
                .is_ok()
                && wait
                    .recv_timeout(std::time::Duration::from_millis(250))
                    .is_err()
            {
                tracing::warn!("simulation did not acknowledge suspend within 250 ms");
            }
        } else {
            let _ = self.commands.send(RuntimeCommand::Suspended(false, None));
        }
    }
    pub fn ready(&self) {
        let _ = self.commands.send(RuntimeCommand::Ready);
    }
    pub fn send(&self, mod_id: String, message: EngineMessage) {
        let _ = self.commands.send(RuntimeCommand::Ipc {
            mod_id,
            message: Box::new(message),
        });
    }
    pub fn load_scene(&self, path: String, request_id: String) {
        let _ = self
            .commands
            .send(RuntimeCommand::LoadScene { path, request_id });
    }
    pub fn take_presentation(&self) -> Option<Presentation> {
        self.shared.presentation.lock().ok()?.take()
    }
    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
    pub fn shutdown(&mut self) -> anyhow::Result<()> {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("simulation thread panicked"))??;
        }
        Ok(())
    }
}
impl Drop for SimulationHandle {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            tracing::error!("simulation shutdown: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(command: RenderCommand) -> Presentation {
        Presentation {
            tick_number: 0,
            world: World::new(),
            motion: Default::default(),
            main_camera: None,
            ticks_per_second: 60.0,
            editor_sequence: 0,
            render_cmds: std::iter::once((command.key(), command)).collect(),
            events: vec![],
            client_commands: vec![],
        }
    }
    #[test]
    fn touch_taps_and_motion_cross_frame_boundaries_once() {
        let mut input = RuntimeInput::default();
        let sample = |id, phase, x| TouchInput {
            id,
            phase,
            position: [x, 7.],
            delta: [x, 0.],
            pressure: 0.5,
            pen: false,
        };
        input.push_touch(sample(1, TouchPhase::Began, 0.));
        input.push_touch(sample(2, TouchPhase::Began, 0.));
        input.push_touch(sample(1, TouchPhase::Ended, 0.));
        input.push_touch(sample(2, TouchPhase::Moved, 2.));
        input.push_touch(sample(2, TouchPhase::Moved, 3.));
        let samples = input.take_tick().10;
        assert_eq!(samples.len(), 4);
        assert_eq!(samples[2].phase, TouchPhase::Ended);
        assert_eq!(samples[3].delta, [5., 0.]);
        let held = input.take_tick().10;
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].phase, TouchPhase::Stationary);
        assert_eq!(held[0].delta, [0.; 2]);
        input.push_touch(sample(2, TouchPhase::Cancelled, 0.));
        assert_eq!(input.take_tick().10[0].phase, TouchPhase::Cancelled);
        assert!(input.take_tick().10.is_empty());
    }
    #[test]
    fn button_edges_are_drained_once_and_capture_loss_discards_them() {
        let mut input = RuntimeInput {
            mouse_captured: true,
            mouse_buttons: vec!["Left".into()],
            mouse_buttons_pressed: vec!["Left".into()],
            mouse_buttons_released: vec!["Right".into()],
            ..Default::default()
        };
        let tick = input.take_tick();
        assert_eq!(tick.3, vec!["Left"]);
        assert_eq!(tick.4, vec!["Left"]);
        assert_eq!(tick.6, vec!["Right"]);
        assert!(input.take_tick().6.is_empty());
        assert!(input.take_tick().4.is_empty());
        input.mouse_buttons_pressed.push("Right".into());
        input.mouse_captured = false;
        let tick = input.take_tick();
        assert!(tick.3.is_empty());
        assert!(tick.4.is_empty());
        input.mouse_captured = true;
        assert!(input.take_tick().4.is_empty());
    }
    #[test]
    fn uncaptured_ticks_discard_queued_mouse_motion() {
        let mut input = RuntimeInput {
            mouse: (10.0, -4.0),
            ..Default::default()
        };
        assert_eq!(input.take_tick().1, (0.0, 0.0));
        input.mouse_captured = true;
        input.mouse = (2.0, 3.0);
        assert_eq!(input.take_tick().1, (2.0, 3.0));
        assert_eq!(input.take_tick().1, (0.0, 0.0));
        input.mouse = (9.0, 1.0);
        input.mouse_captured = false;
        assert_eq!(input.take_tick().1, (0.0, 0.0));
        input.mouse_captured = true;
        assert_eq!(input.take_tick().1, (0.0, 0.0));
    }
    #[test]
    fn skipped_frames_keep_latest_world_and_latest_render_operation() {
        let mut first = snapshot(RenderCommand::UpsertSprite { entity_idx: 0 });
        first.world.allocator.alloc();
        let mut newer = snapshot(RenderCommand::RemoveSprite { entity_idx: 0 });
        newer.ticks_per_second = 23.5;
        first.merge(newer);
        assert_eq!(first.world.allocator.alive_entity_ids().count(), 0);
        assert_eq!(first.ticks_per_second, 23.5);
        assert_eq!(first.render_cmds.len(), 1);
        assert!(matches!(
            first.render_cmds.get(&(0, 0)),
            Some(RenderCommand::RemoveSprite { entity_idx: 0 })
        ));
        first.merge(snapshot(RenderCommand::UpsertMesh { entity_idx: 1 }));
        assert_eq!(first.render_cmds.len(), 2);
    }
}
