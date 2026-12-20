//! Drive the same fixed-step simulation from requestAnimationFrame. Browser
//! main threads cannot block, sleep or transfer GPU handles between workers.
use super::*;
use crate::{
    console::{ConsoleAction, DevConsole},
    presentation::RateMeter,
    runtime::RuntimeInput,
};
use anyhow::{Result, ensure};

/// A borrow of the world between ticks. Rendering on the same thread
/// avoids cloning every component and asset reference per simulation step.
pub struct WebFrame<'a> {
    pub registry: &'a ModRegistry,
    pub debug: &'a DebugLogger,
    pub tps: f32,
    pub world: &'a World,
    pub tick: u64,
    pub main_camera: Option<EntityId>,
    pub render_cmds: &'a mut Vec<RenderCommand>,
}

impl Simulation {
    pub(super) fn publish(&mut self) {
        // The browser presents the authoritative state in the same frame.
        // Leave the render commands in place until the next display update.
        self.changed = false;
    }
}

pub struct WebSimulation {
    simulation: Simulation,
    commands: mpsc::Sender<RuntimeCommand>,
    focused: bool,
    meter: RateMeter,
    tps: f32,
}

impl WebSimulation {
    pub async fn open(
        bytes: Vec<u8>,
        loading: impl AsyncFn(&str, &str, usize, usize),
    ) -> Result<Self> {
        let game = crate::project::load_web_bundle(bytes, &loading).await?;
        loading("Registering script modules", "", 0, 0).await;
        let (commands, rx) = mpsc::channel();
        let simulation = Simulation::new(game, Arc::default(), rx)?;
        Ok(Self {
            simulation,
            commands,
            focused: true,
            meter: RateMeter::default(),
            tps: 0.,
        })
    }

    pub fn vfs(&self) -> VfsHandle {
        self.simulation.vfs.clone()
    }
    pub fn name(&self) -> &str {
        &self.simulation.meta.game.name
    }
    pub fn start(&mut self) -> Result<()> {
        self.commands
            .send(RuntimeCommand::Ready)
            .map_err(|_| anyhow::anyhow!("simulation stopped"))?;
        self.simulation.controls();
        self.simulation.clock.next = Instant::now();
        Ok(())
    }

    /// Run a synchronous SDK operation from a browser event or promise continuation.
    pub fn with_script<R>(&mut self, id: &str, run: impl FnOnce() -> R) -> Result<R> {
        let s = &mut self.simulation;
        ensure!(
            !s.stopped() && s.script_host.is_ready(id),
            "inactive web script"
        );
        Ok(whatever_script_vm::SimulationRuntime::with_web_host(
            &mut |op| s.script_operation(id, op),
            run,
        ))
    }

    pub fn input(&mut self, update: impl FnOnce(&mut RuntimeInput)) -> Result<()> {
        let mut input = self
            .simulation
            .shared
            .input
            .lock()
            .map_err(|_| anyhow::anyhow!("input unavailable"))?;
        update(&mut input);
        Ok(())
    }

    pub fn focus(&mut self, focused: bool, suspended: bool) -> Result<()> {
        if focused != self.focused {
            self.commands
                .send(RuntimeCommand::Focused(focused))
                .map_err(|_| anyhow::anyhow!("simulation stopped"))?;
            self.focused = focused;
        }
        if suspended != self.simulation.suspended {
            self.commands
                .send(RuntimeCommand::Suspended(suspended, None))
                .map_err(|_| anyhow::anyhow!("simulation stopped"))?;
        }
        self.simulation.controls();
        Ok(())
    }

    pub fn command(&mut self, action: ConsoleAction) {
        let command = match action {
            ConsoleAction::SendIpc { mod_id, message } => RuntimeCommand::Ipc { mod_id, message },
            ConsoleAction::LoadScene { path, request_id } => {
                RuntimeCommand::LoadScene { path, request_id }
            }
            _ => return,
        };
        self.simulation.pending_controls.push(command);
    }

    pub fn advance(&mut self, console: &mut DevConsole) -> Result<Vec<ScriptMessage>> {
        let s = &mut self.simulation;
        let now = Instant::now();
        for _ in 0..4 {
            if !s.ready || s.suspended || s.stopped() || s.clock.next > now {
                break;
            }
            // Bound catch-up work to keep input responsive on large scenes.
            if now.elapsed() >= Duration::from_millis(24) {
                break;
            }
            s.tick();
            self.tps = self.meter.record(Instant::now());
            s.clock.complete(now);
            if let Some(error) = &s.fatal_error {
                anyhow::bail!("{error}");
            }
            for loaded in s.registry.iter() {
                let m = &loaded.manifest;
                if m.script
                    .as_ref()
                    .and_then(|c| c.entry_for(RuntimeMode::Client))
                    .is_some()
                {
                    ensure!(
                        s.script_host.contains_mod(&m.meta.id),
                        "mod {} stopped unexpectedly. See the browser console for details",
                        m.meta.id
                    );
                }
            }
        }
        for (owner, message) in s.events.drain(..) {
            console
                .receive_event(&owner, &message)
                .map_err(anyhow::Error::msg)?;
        }
        if let Ok(mut lines) = s.debug.console_mirror().lock() {
            for line in lines.drain(..) {
                console.push_debug_line(line);
            }
        }
        Ok(std::mem::take(&mut s.client_commands))
    }

    pub fn scene(&mut self) -> WebFrame<'_> {
        let s = &mut self.simulation;
        s.collect_pose_updates();
        WebFrame {
            registry: &s.registry,
            debug: &s.debug,
            tps: self.tps,
            world: &s.world,
            tick: s.tick_number,
            main_camera: s.main_camera,
            render_cmds: &mut s.render_cmds,
        }
    }

    /// Latest completed tick. Browser diagnostics read this on demand.
    pub fn latest_tick(&self) -> &crate::runtime::TickTimings {
        &self.simulation.timings
    }

    pub fn record_frame(&self, timings: &crate::runtime::FrameTimings) {
        if let Ok(mut slot) = self.simulation.shared.frame_timings.lock() {
            *slot = Some(timings.clone());
        }
    }

    pub fn stopped(&self) -> bool {
        self.simulation.stopped()
    }
    pub fn shutdown(&mut self) -> Result<()> {
        self.simulation.shutdown()
    }
}
