mod columns;
#[cfg(not(target_arch = "wasm32"))]
mod consent;
mod input_steps;
#[cfg_attr(target_arch = "wasm32", path = "simulation/web_microphone.rs")]
mod microphone;
#[cfg(not(target_arch = "wasm32"))]
mod orchestra;
mod typed;
#[cfg(target_arch = "wasm32")]
pub mod web;
#[cfg(not(target_arch = "wasm32"))]
use super::bridge::Presentation;
use super::{
    LoadedGame, RuntimeMode,
    bridge::{RuntimeCommand, Shared},
    scheduler::TickClock,
};
use crate::profiler::{ScriptSample, Track};
use crate::script::RenderCommand;
use crate::{
    audio::AudioManager,
    debug::DebugLogger,
    ecs::{EntityId, World},
    mods::{GameMeta, ModRegistry},
    script::{
        EngineContext, ScriptHost, dispatch,
        ipc::{EngineMessage, ScriptMessage},
    },
    vfs::VfsHandle,
    watchdog::Watchdog,
};
use anyhow::Context;
use std::sync::{Arc, atomic::Ordering, mpsc};
use web_time::{Duration, Instant};
use whatever_platform::{NativePlatform, Platform};
use whatever_script_vm::{HostReply, HostRequest};
#[cfg(test)]
#[path = "network_demo_tests.rs"]
mod network_demo_tests;
#[cfg(test)]
#[path = "studio_client_tests.rs"]
mod studio_client_tests;
pub struct Simulation {
    mode: RuntimeMode,
    meta: GameMeta,
    registry: Arc<ModRegistry>,
    vfs: VfsHandle,
    debug: DebugLogger,
    script_host: ScriptHost,
    #[cfg(not(target_arch = "wasm32"))]
    orchestra: orchestra::Orchestra,
    microphone: microphone::Microphone,
    network: crate::network::NetworkRegistry,
    discord: crate::discord::Discord,
    services: crate::game_services::GameServices,
    link_gesture: bool,
    console: crate::console::DevConsole,
    fatal_error: Option<String>,
    world: World,
    component_rows: super::component_rows::ComponentRows,
    command_count: usize,
    #[cfg(test)]
    script_messages: Vec<(String, ScriptMessage)>,
    #[cfg(any(target_os = "ios", target_os = "android"))]
    mobile_stats: Option<super::performance::TickStats>,
    timings: super::TickTimings,
    profile: Track,
    samples: Vec<ScriptSample>,
    initial_scene: Option<crate::scene::LoadedScene>,
    physics: crate::physics::PhysicsRegistry,
    audio: AudioManager,
    clock: TickClock,
    scripted_input: Option<super::bridge::RuntimeInput>,
    #[cfg(not(target_arch = "wasm32"))]
    tick_meter: crate::presentation::RateMeter,
    tick_number: u64,
    scripts_initialized: bool,
    pending_controls: Vec<RuntimeCommand>,
    editor_edits: Vec<super::editor::EditorControl>,
    editor_sequence: u64,
    #[cfg(not(target_arch = "wasm32"))]
    editor_published: Instant,
    ready: bool,
    suspended: bool,
    watchdog: Watchdog,
    shared: Arc<Shared>,
    commands: mpsc::Receiver<RuntimeCommand>,
    render_cmds: Vec<crate::script::RenderCommand>,
    moved_roots: Vec<EntityId>,
    events: Vec<(String, ScriptMessage)>,
    client_commands: Vec<ScriptMessage>,
    main_camera: Option<EntityId>,
    changed: bool,
    #[cfg(not(target_arch = "wasm32"))]
    motion: crate::presentation::MotionHistory,
}
impl Simulation {
    pub fn new(
        game: LoadedGame,
        shared: Arc<Shared>,
        commands: mpsc::Receiver<RuntimeCommand>,
    ) -> anyhow::Result<Self> {
        shared.startup.set("Preparing audio");
        let audio = if game.mode == RuntimeMode::Client {
            AudioManager::new()?
        } else {
            AudioManager::headless()
        };
        Self::with_audio(game, shared, commands, audio)
    }
    fn with_audio(
        game: LoadedGame,
        shared: Arc<Shared>,
        commands: mpsc::Receiver<RuntimeCommand>,
        audio: AudioManager,
    ) -> anyhow::Result<Self> {
        let LoadedGame {
            services,
            platform,
            mode,
            network,
            meta,
            registry,
            vfs,
            debug,
        } = game;
        let clock = TickClock::new(meta.game.tick_rate)?;
        shared.startup.set("Starting the script runtime");
        let mut script_host = ScriptHost::new()?;
        let system = script_host.runtime.as_ref().is_some_and(|vm| vm.uses_jsc());
        let active = if system {
            crate::project::ScriptVm::JscTrusted
        } else {
            crate::project::ScriptVm::Wasm
        };
        #[cfg(target_arch = "wasm32")]
        tracing::info!("Script runtime: browser JavaScript");
        #[cfg(not(target_arch = "wasm32"))]
        tracing::info!(
            script_vm = active.id(),
            "Script runtime: {}",
            active.label()
        );
        let _ = shared.script_vm.set(active);
        #[cfg(not(target_arch = "wasm32"))]
        let mut microphone = microphone::Microphone::default();
        #[cfg(target_arch = "wasm32")]
        let microphone = microphone::Microphone;
        for loaded_mod in registry.iter() {
            let Some(ref script_cfg) = loaded_mod.manifest.script else {
                continue;
            };
            let Some(script_entry) = script_cfg.entry_for(mode) else {
                continue;
            };
            let mod_id = &loaded_mod.manifest.meta.id;
            #[cfg(target_arch = "wasm32")]
            let package = registry
                .web_scripts
                .get(mod_id)
                .context("missing web script package")?
                .clone();
            #[cfg(not(target_arch = "wasm32"))]
            let package = crate::script::compile_with_packs(
                &registry,
                mod_id,
                system,
                (mode == RuntimeMode::Client).then_some(&shared.startup),
            )?;
            #[cfg(not(target_arch = "wasm32"))]
            if mode == RuntimeMode::Client && loaded_mod.manifest.permissions.microphone {
                shared
                    .startup
                    .set(format!("Microphone permission · {mod_id}"));
                match consent::authorize(
                    &registry,
                    &meta.game.id,
                    mod_id,
                    script_entry,
                    &package.modules,
                ) {
                    Ok(true) => {
                        microphone.grants.insert(mod_id.clone());
                    }
                    Ok(false) => {}
                    Err(error) => tracing::warn!(%mod_id,%error,"microphone access unavailable"),
                }
            }
            shared.startup.task(
                "Registering script modules",
                format!("{mod_id} · {} modules", package.modules.len()),
                None,
            );
            script_host.register(mod_id, package, script_entry, mode)?;
        }
        shared.startup.set("Registering components");
        let mut world = World::new();
        // Live script reads and full editor snapshots have no ScenePublisher consumer.
        world.skip_scene_journal = true;
        for (owner, script) in &script_host.scripts {
            for definition in &script.package.definitions {
                world.register_component(owner, definition.clone())?;
            }
        }

        shared.startup.set("Preparing the opening scene");
        let initial_scene = if let Some(path) = registry.startup_scene()? {
            Some(
                crate::scene::SceneDocument::load_checked(
                    vfs.as_ref(),
                    path,
                    &mut world,
                    &registry,
                )
                .context("preload core initial_scene")?,
            )
        } else {
            None
        };
        shared.startup.set("Collecting the opening scene");
        let render_cmds =
            RenderCommand::upsert_hierarchy(&world, world.allocator.alive_entity_ids());
        let main_camera = world.opening_camera();
        let mut physics = crate::physics::PhysicsRegistry::default();
        physics.invalidate();
        let network = crate::network::NetworkRegistry::new(network);
        #[cfg(not(target_arch = "wasm32"))]
        let network = network.with_store(services.network(), &meta.game.id);
        Ok(Self {
            mode,
            meta,
            registry,
            vfs,
            debug,
            #[cfg(not(target_arch = "wasm32"))]
            orchestra: orchestra::Orchestra::new(
                script_host.runtime.as_ref().context("missing VM")?,
            ),
            script_host,
            microphone,
            network,
            discord: crate::discord::Discord::new(mode, &platform.discord),
            services,
            link_gesture: false,
            console: crate::console::DevConsole::new(),
            fatal_error: None,
            world,
            command_count: 0,
            component_rows: Default::default(),
            #[cfg(test)]
            script_messages: Vec::new(),
            #[cfg(any(target_os = "ios", target_os = "android"))]
            mobile_stats: whatever_platform::mobile::stats_enabled()
                .then(super::performance::TickStats::new),
            timings: Default::default(),
            profile: Track::default(),
            samples: Vec::new(),
            initial_scene,
            physics,
            audio,
            clock,
            scripted_input: None,
            #[cfg(not(target_arch = "wasm32"))]
            tick_meter: Default::default(),
            tick_number: 0,
            scripts_initialized: false,
            pending_controls: vec![],
            editor_edits: vec![],
            editor_sequence: 0,
            #[cfg(not(target_arch = "wasm32"))]
            editor_published: Instant::now()
                .checked_sub(Duration::from_secs(1))
                .unwrap_or_else(Instant::now),
            ready: false,
            suspended: false,
            watchdog: Watchdog::new(Duration::from_millis(500)),
            shared,
            commands,
            render_cmds,
            moved_roots: Vec::new(),
            events: vec![],
            client_commands: vec![],
            main_camera,
            changed: true,
            #[cfg(not(target_arch = "wasm32"))]
            motion: Default::default(),
        })
    }
    fn network_events(&mut self) {
        for (owner, message) in self.network.poll() {
            if !self.script_host.send(&owner, &message, &mut self.debug) {
                self.network.remove_mod(&owner);
            }
        }
    }
    fn stopped(&self) -> bool {
        self.fatal_error.is_some() || self.shared.stop.load(Ordering::Relaxed)
    }
    fn controls(&mut self) {
        self.microphone.expire();
        while let Ok(command) = self.commands.try_recv() {
            match command {
                RuntimeCommand::Focused(focused) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    if !focused {
                        self.network.silence_voice();
                    }
                    self.microphone.focus(focused && !self.suspended)
                }
                RuntimeCommand::Suspended(value, ack) => {
                    if value {
                        #[cfg(not(target_arch = "wasm32"))]
                        self.network.silence_voice();
                        self.microphone.focus(false);
                    }
                    if self.suspended == value {
                        if let Some(done) = ack {
                            let _ = done.send(());
                        }
                        continue;
                    }
                    self.suspended = value;
                    if self.scripts_initialized {
                        let event = if value {
                            EngineMessage::Suspending
                        } else {
                            EngineMessage::Resumed
                        };
                        let ids: Vec<_> = self
                            .registry
                            .iter()
                            .map(|m| m.manifest.meta.id.clone())
                            .collect();
                        for id in ids {
                            if !self.script_host.is_ready(&id) {
                                continue;
                            }
                            self.script_host.send(&id, &event, &mut self.debug);
                            if let Err(error) = self.run_script(&id, false) {
                                tracing::warn!(%id,%error,"lifecycle handler failed");
                            }
                        }
                    }
                    // A long-running save or resume callback must not create simulation debt.
                    self.clock.next = Instant::now() + self.clock.interval;
                    self.client_commands
                        .retain(|c| !matches!(c, ScriptMessage::Rumble { .. }));
                    if let Ok(mut slot) = self.shared.presentation.lock()
                        && let Some(frame) = slot.as_mut()
                    {
                        frame
                            .client_commands
                            .retain(|c| !matches!(c, ScriptMessage::Rumble { .. }));
                    }
                    if let Some(done) = ack {
                        let _ = done.send(());
                    }
                }
                RuntimeCommand::Ready => {
                    if !self.ready {
                        self.ready = true;
                        self.clock.next = Instant::now() + self.clock.interval;
                    }
                }
                RuntimeCommand::ConsoleInput(input) if self.console.is_shutdown_command(&input) => {
                    self.shared.stop.store(true, Ordering::Relaxed);
                }
                command => self.pending_controls.push(command),
            }
        }
    }
    pub fn run(mut self) -> anyhow::Result<()> {
        let mut steps = if input_steps::enabled(self.mode) {
            self.scripted_input = Some(Default::default());
            tracing::info!("STEP_RATE {}", 1.0 / self.clock.interval.as_secs_f64());
            Some(input_steps::Steps::listen()?)
        } else {
            None
        };
        while !self.stopped() {
            self.controls();
            if self.ready
                && !self.suspended
                && let (Some(steps), Some(input)) = (&mut steps, &mut self.scripted_input)
            {
                match steps.advance(input)? {
                    input_steps::Advance::Tick => {
                        self.clock.next = Instant::now();
                        self.tick();
                    }
                    input_steps::Advance::Idle => {}
                    input_steps::Advance::Closed => {
                        self.shared.stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                continue;
            }
            if self.ready && !self.suspended && Instant::now() >= self.clock.next {
                self.tick();
                self.clock.complete(Instant::now());
            }
            let wait = if self.ready && !self.suspended {
                self.clock
                    .next
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(5))
            } else {
                Duration::from_millis(5)
            };
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
        self.shutdown()
    }
    fn shutdown(&mut self) -> anyhow::Result<()> {
        self.microphone.focus(false);
        self.network.shutdown();
        self.network_events();
        let order = self
            .registry
            .iter()
            .map(|loaded| loaded.manifest.meta.id.clone())
            .collect::<Vec<_>>();
        for id in order {
            if self.script_host.contains_mod(&id) {
                self.script_host.send(
                    &id,
                    &EngineMessage::Shutdown { exit_code: 0 },
                    &mut self.debug,
                );
                if let Err(error) = self.run_script(&id, false) {
                    tracing::warn!(mod_id=%id,%error,"mod shutdown callback failed");
                }
            }
        }
        self.script_host.shutdown_all(0, &mut self.debug);
        self.discord.shutdown();
        self.services = Default::default();
        tracing::info!(ticks = self.tick_number, "simulation stopped");
        if let Some(error) = self.fatal_error.take() {
            anyhow::bail!(error);
        }
        Ok(())
    }
    fn server_command(&mut self, input: &str) {
        let console = &mut self.console;
        let action = console.execute_headless(
            input,
            &self.registry,
            self.vfs.as_ref(),
            self.debug.shared_switches(),
            &self.world,
        );
        match action {
            crate::console::ConsoleAction::Quit => self.shared.stop.store(true, Ordering::Relaxed),
            crate::console::ConsoleAction::SendIpc { mod_id, message } => {
                if !self.script_host.send(&mod_id, &message, &mut self.debug) {
                    console.handle_command_response(
                        vec![],
                        Some("command's mod is unavailable".into()),
                    );
                    console.discard_output();
                }
            }
            crate::console::ConsoleAction::LoadScene { path, request_id } => {
                self.load_scene(&path, request_id);
            }
            crate::console::ConsoleAction::SetFpsCap(_)
            | crate::console::ConsoleAction::SetVsync(_) => {
                tracing::warn!("presentation settings are unavailable on a headless server")
            }
            crate::console::ConsoleAction::None => {}
        }
    }
    fn load_scene(&mut self, path: &str, request_id: String) {
        let (output, error) = match crate::scene::SceneDocument::load_checked(
            self.vfs.as_ref(),
            path,
            &mut self.world,
            &self.registry,
        ) {
            Ok(scene) => {
                self.physics.invalidate();
                self.render_cmds.extend(RenderCommand::upsert_hierarchy(
                    &self.world,
                    scene.entity_ids.iter().filter_map(|id| EntityId::parse(id)),
                ));
                (
                    vec![format!(
                        "Loaded {} entities in {:.2} ms",
                        scene.entity_ids.len(),
                        scene.load_time
                    )],
                    None,
                )
            }
            Err(error) => (vec![], Some(format!("{error:#}"))),
        };
        let response = ScriptMessage::CommandResponse {
            request_id,
            output,
            error,
        };
        if self.mode == RuntimeMode::Client {
            self.events.push(("core".into(), response));
        } else {
            self.console_message("core", &response);
        }
        self.changed = true;
    }

    fn console_message(&mut self, mod_id: &str, message: &ScriptMessage) {
        let console = &mut self.console;
        match message {
            ScriptMessage::RegisterCommand {
                name,
                description,
                subcommands,
                args,
                has_handler,
            } => {
                let spec = crate::script::ipc::CommandNodeSpec {
                    name: name.clone(),
                    description: description.clone(),
                    subcommands: subcommands.clone(),
                    args: args.clone(),
                    has_handler: *has_handler,
                };
                if let Err(error) = console.registry.register_mod(
                    mod_id,
                    crate::console::command_node_from_spec(&spec, mod_id),
                ) {
                    tracing::error!("command registration: {error}");
                    self.fatal_error = Some(error);
                }
            }
            ScriptMessage::CommandResponse {
                request_id,
                output,
                error,
            } if console
                .pending_invoke
                .as_ref()
                .is_some_and(|pending| pending.request_id == *request_id) =>
            {
                console.handle_command_response(output.clone(), error.clone());
                console.discard_output();
            }
            _ => {}
        }
    }
    fn message(&mut self, id: String, message: ScriptMessage) {
        #[cfg(test)]
        self.script_messages.push((id.clone(), message.clone()));
        match &message {
            ScriptMessage::RegisterCommand { .. }
            | ScriptMessage::CommandResponse { .. }
            | ScriptMessage::ArgSuggestResponse { .. } => {
                // Validate registrations on the simulation worker in both modes.
                self.console_message(&id, &message);
                if self.stopped() {
                    return;
                }
                if self.mode == RuntimeMode::Client {
                    self.events.push((id, message));
                    self.changed = true;
                }
                return;
            }
            _ => {}
        }
        let result = dispatch(
            &id,
            message,
            EngineContext {
                mode: self.mode,
                link_gesture: &mut self.link_gesture,
                network: &mut self.network,
                script_host: &mut self.script_host,
                registry: &self.registry,
                game: &self.meta.game,
                debug: &mut self.debug,
                world: &mut self.world,
                physics: &mut self.physics,
                vfs: &self.vfs,
                audio: &mut self.audio,
            },
        );
        if let Some(rate) = result.new_tick_rate
            && let Err(error) = self.clock.set_rate(rate)
        {
            tracing::warn!("ignoring invalid tick rate: {error}");
        }
        if let Some(camera) = result.set_main_camera {
            self.main_camera = camera;
        }
        if let Some(fps) = result.new_fps_cap
            && fps.is_none_or(|rate| TickClock::interval_for_rate(rate).is_ok())
        {
            self.client_commands.push(ScriptMessage::SetFpsCap { fps });
        }
        if let Some(enabled) = result.new_vsync {
            self.client_commands
                .push(ScriptMessage::SetVsync { enabled });
        }
        self.render_cmds.extend(result.render_cmds);
        self.client_commands.extend(result.client_commands);
        self.changed = true;
    }
    fn tick(&mut self) {
        let profiling = self.shared.profiling.active();
        self.profile = Track::new(profiling);
        self.watchdog.start_tick();
        let start = Instant::now();
        self.command_count = 0;
        let tick_delta = self.tick_commands();
        self.timings = super::TickTimings {
            profiling,
            tick_number: self.tick_number,
            tick_rate: 1.0 / self.clock.interval.as_secs_f64(),
            scripts_ms: super::performance::elapsed(start),
            commands: self.command_count,
            hosts: self.script_host.scripts.len(),
            build: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .into(),
            platform: format!("{}-{}", NativePlatform::NAME, std::env::consts::ARCH),
            ..Default::default()
        };
        self.watchdog.phase("commands", "");
        self.profile.mark("Scripts");
        self.finish_tick(tick_delta);
        self.watchdog.phase("timings", "");
        self.timings.total_ms = super::performance::elapsed(start);
        #[cfg(any(target_os = "ios", target_os = "android"))]
        if let Some(stats) = &mut self.mobile_stats {
            stats.record(&self.timings);
        }
        self.timings.entities = self.world.allocator.alive_entity_ids().count();
        self.timings.frame = self
            .shared
            .frame_timings
            .lock()
            .ok()
            .and_then(|frame| frame.clone());
        for loaded in self.registry.iter() {
            self.script_host.send(
                &loaded.manifest.meta.id,
                &EngineMessage::Performance {
                    sample: Box::new(self.timings.clone()),
                },
                &mut self.debug,
            );
        }
        if profiling {
            self.profile.mark("Telemetry");
            #[cfg(not(target_arch = "wasm32"))]
            if self.shared.profiling.snapshot_due()
                && let Some(runtime) = self.script_host.runtime.as_mut()
            {
                for sample in &mut self.samples {
                    sample.memory = runtime.profile_memory(&sample.id);
                }
                self.profile.mark("Manual heap snapshot");
            }
            self.shared.profiling.push(
                &self.timings,
                std::mem::take(&mut self.profile),
                std::mem::take(&mut self.samples),
            );
        }
        self.watchdog.end_tick();
    }

    /// Gather external state, then run each mod directly in dependency order.
    fn tick_commands(&mut self) -> f64 {
        self.services.pump();
        self.initialize_scripts();
        self.tick_number += 1;
        #[cfg(target_vendor = "uwp")]
        if (self.tick_number == 1 || self.tick_number.is_multiple_of(600))
            && let Some(([baseline, dfg, ftl], [baseline_peak_us, dfg_peak_us, ftl_peak_us])) = self
                .script_host
                .runtime
                .as_ref()
                .and_then(|vm| vm.jit_stats())
        {
            tracing::info!(
                tick = self.tick_number,
                baseline,
                dfg,
                ftl,
                baseline_peak_us,
                dfg_peak_us,
                ftl_peak_us,
                "JSC installed code blocks"
            );
        }
        self.physics.begin_tick(self.tick_number);
        let tick_delta = self.clock.interval.as_secs_f64();
        for id in self.script_host.reap_exited() {
            #[cfg(not(target_arch = "wasm32"))]
            self.orchestra.remove(&id);
            #[cfg(not(target_arch = "wasm32"))]
            self.audio.cancel_sequences(&id);
            if id == "core" {
                self.discord.shutdown();
                #[cfg(not(target_arch = "wasm32"))]
                self.network.detach_store();
                self.services = Default::default();
            }
            self.microphone.remove(&id);
            self.network.remove_mod(&id);
        }
        for command in std::mem::take(&mut self.pending_controls) {
            match command {
                RuntimeCommand::ConsoleInput(input) => self.server_command(&input),
                RuntimeCommand::LoadScene { path, request_id } => {
                    self.load_scene(&path, request_id);
                }
                RuntimeCommand::Ipc { mod_id, message } => {
                    self.script_host.send(&mod_id, &message, &mut self.debug);
                }
                RuntimeCommand::Editor(edit) => self.editor_edits.push(edit),
                RuntimeCommand::Ready
                | RuntimeCommand::Focused(_)
                | RuntimeCommand::Suspended(..) => {}
            }
        }
        self.watchdog.phase("network", "");
        self.profile.mark("Controls");
        self.network_events();
        self.profile.mark("Network");
        self.watchdog.phase("audio", "");
        #[cfg(not(target_arch = "wasm32"))]
        for completed in self.audio.poll_sequences() {
            let (duration_ms, sample_rate, channels, error) = match completed.result {
                Ok(meta) => (meta.duration_ms, meta.sample_rate, meta.channels, None),
                Err(e) => (None, 0, 0, Some(format!("{e:#}"))),
            };
            self.script_host.send(
                &completed.mod_id,
                &EngineMessage::AudioLoaded {
                    request_id: completed.request_id,
                    audio_id: completed.audio_id,
                    duration_ms,
                    sample_rate,
                    channels,
                    error,
                },
                &mut self.debug,
            );
        }
        for (mod_id, audio_id) in self.audio.poll_finished() {
            self.script_host.send(
                &mod_id,
                &EngineMessage::AudioClose { audio_id },
                &mut self.debug,
            );
        }
        let (
            keys_pressed,
            mouse_delta,
            mouse_captured,
            mouse_buttons,
            mouse_buttons_pressed,
            controllers,
            mouse_buttons_released,
            pointer,
            unfocused,
            console_open,
            touches,
            viewport,
        ) = if let Some(input) = &mut self.scripted_input {
            input.take_tick()
        } else if let Ok(mut input) = self.shared.input.lock() {
            input.take_tick()
        } else {
            Default::default()
        };
        self.link_gesture = self.mode == RuntimeMode::Client
            && self.scripted_input.is_none()
            && !unfocused
            && !console_open
            && (pointer.as_ref().is_some_and(|p| p.pressed) || controllers.has_button_press());
        let tick = EngineMessage::Tick {
            tick_number: self.tick_number,
            delta_seconds: tick_delta,
            keys_pressed,
            mouse_delta: [mouse_delta.0, mouse_delta.1],
            mouse_captured,
            focused: !unfocused,
            console_open,
            mouse_buttons: mouse_buttons.into_boxed_slice(),
            mouse_buttons_pressed: mouse_buttons_pressed.into_boxed_slice(),
            controllers,
            mouse_buttons_released: mouse_buttons_released.into_boxed_slice(),
            pointer,
            touches,
            viewport,
        };
        self.profile.mark("Audio and input");
        // The registry supplies dependency/load order.
        let order: Vec<String> = self
            .registry
            .iter()
            .map(|loaded| loaded.manifest.meta.id.clone())
            .filter(|id| self.script_host.is_ready(id))
            .collect();
        for id in &order {
            self.watchdog.phase("script", id);
            self.script_host.send(id, &tick, &mut self.debug);
            if let Err(error) = self.run_script(id, false) {
                tracing::error!(mod_id=%id,error=%format!("{error:#}"),"mod execution failed");
                self.script_host.terminate(id);
            }
        }
        self.link_gesture = false;
        tick_delta
    }

    fn initialize_scripts(&mut self) {
        if self.scripts_initialized {
            return;
        }
        let order = self
            .registry
            .iter()
            .map(|loaded| loaded.manifest.meta.id.clone())
            .collect::<Vec<_>>();
        for id in order {
            if !self.script_host.contains_mod(&id) {
                continue;
            }
            self.shared
                .startup
                .task("Starting the mod", id.as_str(), None);
            let result = self.run_script(&id, true);
            if let Err(error) = result {
                tracing::error!(mod_id=%id,%error,"mod initialization failed");
                self.script_host.terminate(&id);
                continue;
            }
            self.shared
                .startup
                .task("Running initializers", id.as_str(), None);
            self.script_host.send(
                &id,
                &EngineMessage::Init {
                    viewport: self
                        .shared
                        .input
                        .lock()
                        .ok()
                        .and_then(|i| i.viewport.clone()),
                    initial_scene: self.initial_scene.clone(),
                    mod_id: id.clone(),
                    engine_version: env!("CARGO_PKG_VERSION").into(),
                    build_number: self.registry.build_number,
                    game_version: self.registry.game.as_ref().map(|(_, v)| v.clone()),
                    mode: self.mode,
                },
                &mut self.debug,
            );
            if let Err(error) = self.run_script(&id, false) {
                tracing::error!(mod_id=%id,%error,"mod init callback failed");
                self.script_host.terminate(&id);
            }
        }
        self.shared.startup.set("Preparing the first frame");
        self.scripts_initialized = true;
    }

    fn run_script(&mut self, id: &str, boot: bool) -> anyhow::Result<()> {
        let package = if boot {
            let script = self.script_host.scripts.get(id).context("mod sources")?;
            Some(serde_json::to_string(
                &serde_json::json!({"modules":script.package.modules,"definitions":script.package.definitions,"sdk_imports":script.package.sdk_imports,"entry":script.entry,"mode":script.mode.to_string()}),
            )?)
        } else {
            None
        };
        let mut runtime = self
            .script_host
            .runtime
            .take()
            .context("runtime already executing")?;
        let messages = self.script_host.take_messages(id);
        let mut sample = self.profile.start().map(|_| ScriptSample::new(id));
        let mut dispatch = |operation| self.script_operation(id, operation);
        let mut handler = |operation| -> anyhow::Result<HostReply> {
            if let HostRequest::Json(ref request) = operation
                && request["op"] == "profile_scope"
            {
                if let Some(s) = &mut sample {
                    s.scope(request["begin"].as_str());
                }
                return Ok(HostReply::Json(serde_json::Value::Null));
            }
            if let Some(s) = &mut sample {
                let poll = matches!(
                    &operation,
                    HostRequest::Json(r) if r["op"] == "orchestra" && r["action"] == "poll"
                );
                let result = s.call(operation, &mut dispatch);
                if poll
                    && s.orchestra.len() < 4
                    && let Ok(HostReply::Json(reply)) = &result
                    && let Some(stats) = reply.get("stats")
                {
                    s.orchestra.push(stats.clone());
                }
                result
            } else {
                dispatch(operation)
            }
        };
        let result = (|| -> anyhow::Result<()> {
            if let Some(package) = package {
                runtime.scoped_calls(id, "load_package", &package, &mut handler)?;
                #[cfg(not(target_arch = "wasm32"))]
                runtime.scoped_calls(id,"evaluate","if(globalThis.__bootError)throw new Error(__bootError); if(!globalThis.__ready)throw new Error('Module initialization did not complete'); null",&mut handler)?;
            }
            for message in messages {
                runtime.scoped_calls(
                    id,
                    "deliver",
                    &serde_json::to_string(&message)?,
                    &mut handler,
                )?;
            }
            Ok(())
        })();
        if let Some(mut sample) = sample {
            sample.finish();
            self.samples.push(sample);
        }
        self.script_host.runtime = Some(runtime);
        if result.is_err() {
            self.world.graphics.remove(id);
            self.changed = true;
        }
        if result.is_ok()
            && boot
            && let Some(script) = self.script_host.scripts.get_mut(id)
        {
            script.booted = true;
        }
        result
    }

    fn script_operation(&mut self, id: &str, operation: HostRequest) -> anyhow::Result<HostReply> {
        let HostRequest::Json(mut request) = operation else {
            return self.typed_call(id, operation).map(HostReply::Bytes);
        };
        if request["op"] == "graphics" {
            let available = self.mode == RuntimeMode::Client;
            if request["action"] == "available" {
                return Ok(HostReply::Json(available.into()));
            }
            anyhow::ensure!(available, "graphics requires a client");
            let trusted = matches!(
                self.shared.script_vm.get(),
                Some(crate::project::ScriptVm::JscTrusted)
            );
            #[cfg(not(target_arch = "wasm32"))]
            if matches!(
                request["action"].as_str(),
                Some("exportPng" | "capturePng" | "pngStatus")
            ) {
                anyhow::ensure!(
                    request["action"] != "capturePng" || trusted,
                    "frame capture requires a trusted native client"
                );
                let result = self
                    .world
                    .graphics
                    .png_command(&self.meta.game, id, request)?;
                if result.is_null() {
                    self.changed = true;
                }
                return Ok(HostReply::Json(result));
            }
            if request["action"] == "passTime" {
                return self
                    .world
                    .graphics
                    .pass_time(id, &request)
                    .map(HostReply::Json);
            }
            if request["action"] == "pollCompute" {
                let bytes = self.world.graphics.poll_compute(id)?;
                self.changed |= !bytes.is_empty();
                return Ok(HostReply::Json(serde_json::to_value(bytes)?));
            }
            if request["action"] == "memoryUsage" {
                return Ok(HostReply::Json(
                    self.world.graphics.memory_usage(id, trusted),
                ));
            }
            let result = self.world.graphics.command_with_manifest(
                id,
                self.registry.get(id),
                self.vfs.as_ref(),
                request,
                trusted,
            )?;
            self.changed = true;
            return Ok(HostReply::Json(result));
        }
        if request["op"] == "orchestra" {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let script = self.script_host.scripts.get(id).context("unknown script")?;
                return self
                    .orchestra
                    .call(id, &script.package, script.mode.to_string(), request)
                    .map(HostReply::Json);
            }
            #[cfg(target_arch = "wasm32")]
            return Ok(HostReply::Json(
                serde_json::json!({"available": false, "musicians": 0}),
            ));
        }
        if request["op"] == "mesh_list" {
            let paths = crate::renderer::mesh_info::list(
                self.vfs.as_ref(),
                id,
                request["prefix"].as_str().context("missing model folder")?,
            )?;
            return Ok(HostReply::Json(serde_json::to_value(paths)?));
        }
        if request["op"] == "mesh_info" {
            let info = crate::renderer::mesh_info::inspect(
                self.vfs.as_ref(),
                request["path"].as_str().context("missing model path")?,
                request["scene"].as_str(),
                request["collision"] == true,
            )?;
            return Ok(HostReply::Json(serde_json::to_value(info)?));
        }
        if request["op"] == "game_services" {
            return Ok(HostReply::Json(self.services.call(
                id,
                &request,
                &mut self.link_gesture,
            )));
        }
        if request["op"] == "discord" {
            if request["action"] == "invite" {
                let sent = crate::discord::invite(
                    id,
                    request["code"].as_str().unwrap_or_default(),
                    &mut self.link_gesture,
                    NativePlatform::open_link,
                );
                return Ok(HostReply::Json(serde_json::Value::Bool(sent)));
            }
            return self.discord.call(id, &request).map(HostReply::Json);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if request["op"] == "steam_voice" {
            return self
                .network
                .voice(
                    id,
                    request,
                    &self.audio,
                    self.microphone.focused && !self.suspended,
                    &mut self.link_gesture,
                )
                .map(HostReply::Json);
        }
        if request["op"] == "microphone" {
            return self.microphone.call(id, &request).map(HostReply::Json);
        }
        if request["op"] == "command" {
            let message: ScriptMessage = serde_json::from_value(request["message"].take())?;
            // Only removal calls need the exact set of affected lifecycle bindings.
            let removed = match &message {
                ScriptMessage::EntityDestroy { entity_id } if request["track_removal"] == true => {
                    EntityId::parse(entity_id).map(|root| {
                        self.world
                            .hierarchy([root])
                            .into_iter()
                            .map(|e| e.to_string())
                            .collect::<Vec<_>>()
                    })
                }
                ScriptMessage::ComponentRemove { entity_id, .. }
                    if request["track_removal"] == true =>
                {
                    EntityId::parse(entity_id).map(|e| vec![e.to_string()])
                }
                _ => None,
            };
            self.command_count += 1;
            self.message(id.into(), message);
            let messages = self.script_host.take_messages(id);
            let value = if let Some(removed) = removed {
                serde_json::json!({"removed":removed,"messages":messages})
            } else {
                serde_json::to_value(messages)?
            };
            return Ok(HostReply::Json(value));
        }
        self.script_query(&request).map(HostReply::Json)
    }

    fn script_query(&mut self, request: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
        use serde_json::json;
        match request["op"].as_str().context("missing host operation")? {
            "component_row" => {
                let Some(id) = request["id"].as_str().and_then(EntityId::parse) else {
                    return Ok(serde_json::Value::Null);
                };
                let kind = request["kind"].as_str().context("invalid component type")?;
                if kind == "core:mesh_renderer" && request["presenceOnly"] == true {
                    return Ok(
                        if self.world.allocator.is_alive(&id)
                            && self.world.mesh_renderers.contains_key(&id.index)
                        {
                            serde_json::Value::Bool(true)
                        } else {
                            serde_json::Value::Null
                        },
                    );
                }
                if kind == "core:world_transform" {
                    let Some(pose) = self.world.script_world_pose(id) else {
                        return Ok(serde_json::Value::Null);
                    };
                    let mut ancestors = vec![id.to_string()];
                    let mut cursor = id;
                    while let Some(parent) = self.world.get_parent(&cursor) {
                        ancestors.push(parent.to_string());
                        if ancestors.len() > self.world.allocator.len() {
                            anyhow::bail!("cyclic transform hierarchy");
                        }
                        cursor = parent;
                    }
                    return Ok(json!({"data":pose, "instance_id":null, "ancestors":ancestors}));
                }
                Ok(self.world.get_component(&id, kind).map_or(
                    serde_json::Value::Null,
                    |data| json!({
                        "data": data,
                        "instance_id": self.world.component_instances.get(kind)
                            .and_then(|instances| instances.get(&id.index)).map(ToString::to_string),
                    }),
                ))
            }
            "component_patch" => {
                let id = request["id"]
                    .as_str()
                    .and_then(EntityId::parse)
                    .context("invalid entity handle")?;
                let kind = request["kind"].as_str().context("invalid component type")?;
                anyhow::ensure!(
                    !crate::physics::PhysicsRegistry::is_read_only(kind),
                    "component is read-only"
                );
                let mut data = self
                    .world
                    .get_component(&id, kind)
                    .context("component handle is stale")?;
                let fields = data.as_object_mut().context("invalid component data")?;
                for (key, value) in request["data"]
                    .as_object()
                    .context("invalid component patch")?
                {
                    fields.insert(key.clone(), value.clone());
                }
                crate::ecs::resolve_references(&mut data, &mut |reference| {
                    EntityId::parse(reference).filter(|id| self.world.is_alive(id))
                })?;
                let data = self
                    .physics
                    .normalize_component(&mut self.world, id, kind, data)?;
                anyhow::ensure!(
                    self.world.set_component(&id, kind, data),
                    "component update was rejected"
                );
                self.physics.component_changed(&self.world, id, kind);
                if matches!(
                    kind,
                    "core:transform"
                        | "core:sprite_renderer"
                        | "core:text_renderer"
                        | "core:mesh_renderer"
                ) {
                    self.render_cmds
                        .extend(RenderCommand::upsert_hierarchy(&self.world, [id]));
                }
                self.changed = true;
                Ok(serde_json::Value::Null)
            }
            "query_entities" => {
                let values = request["kinds"]
                    .as_array()
                    .context("invalid component query")?;
                anyhow::ensure!(values.len() <= 64, "component query exceeds limit");
                let kinds = values
                    .iter()
                    .map(|value| value.as_str().context("invalid component type"))
                    .collect::<anyhow::Result<Vec<_>>>()?;
                Ok(json!(
                    self.world
                        .query_ids(&kinds)
                        .into_iter()
                        .map(|id| id.to_string())
                        .collect::<Vec<_>>()
                ))
            }
            "query_tags" => {
                let query = &request["query"];
                let filters = |field: &str| -> anyhow::Result<Vec<String>> {
                    match query.get(field) {
                        None => Ok(Vec::new()),
                        Some(value) => {
                            let values = value.as_array().context("invalid tag filter")?;
                            anyhow::ensure!(values.len() <= 32, "tag filter exceeds limit");
                            values
                                .iter()
                                .map(|value| {
                                    value.as_str().map(str::to_owned).context("invalid tag")
                                })
                                .collect()
                        }
                    }
                };
                let all = filters("all")?;
                let any = filters("any")?;
                let none = filters("none")?;
                Ok(json!(
                    self.world
                        .allocator
                        .alive_entity_ids()
                        .filter(|id| {
                            if query["includeDisabled"] != true && !self.world.is_active(id) {
                                return false;
                            }
                            let tags = self.world.tags.get(&id.index);
                            let has = |tag: &String| tags.is_some_and(|tags| tags.contains(tag));
                            all.iter().all(has)
                                && (any.is_empty() || any.iter().any(has))
                                && !none.iter().any(has)
                        })
                        .map(|id| id.to_string())
                        .collect::<Vec<_>>()
                ))
            }
            "entity_record" => Ok(serde_json::to_value(
                request["id"]
                    .as_str()
                    .and_then(EntityId::parse)
                    .and_then(|id| crate::ecs::entity_snapshot(&self.world, id)),
            )?),
            "entity_alive" => Ok(json!(
                request["id"]
                    .as_str()
                    .and_then(EntityId::parse)
                    .is_some_and(|id| self.world.is_alive(&id))
            )),
            "entity_metadata" => Ok(serde_json::to_value(
                request["id"]
                    .as_str()
                    .and_then(EntityId::parse)
                    .and_then(|id| crate::ecs::entity_metadata(&self.world, id)),
            )?),
            "entity_list" => Ok(json!(
                self.world
                    .allocator
                    .alive_entity_ids()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
            )),
            "component_rows" => {
                #[derive(serde::Serialize)]
                struct Row<'a> {
                    entity_id: String,
                    component_type: &'a str,
                    instance_id: Option<String>,
                    data: &'a serde_json::Value,
                    active: bool,
                }

                let kinds = request["kinds"]
                    .as_array()
                    .context("expected component types")?;
                anyhow::ensure!(kinds.len() <= 10000, "too many component types");
                let mut rows = Vec::new();
                for kind in kinds {
                    let kind = kind.as_str().context("invalid component type")?;
                    let Some(components) = self.world.custom.get(kind) else {
                        continue;
                    };
                    let instances = self.world.component_instances.get(kind);
                    let mut entries: Vec<_> = components.iter().collect();
                    entries.sort_unstable_by_key(|(index, _)| **index);
                    rows.extend(entries.into_iter().filter_map(|(&index, data)| {
                        let id = self.world.allocator.live_id(index)?;
                        self.world.is_active(&id).then(|| Row {
                            entity_id: id.to_string(),
                            component_type: kind,
                            instance_id: instances
                                .and_then(|instances| instances.get(&index))
                                .map(ToString::to_string),
                            data,
                            active: true,
                        })
                    }));
                }
                Ok(serde_json::to_value(rows)?)
            }
            "scene_info" => Ok(
                json!({"revision":self.tick_number,"camera":self.main_camera.map(|id|id.to_string())}),
            ),
            _ => anyhow::bail!("unsupported engine operation"),
        }
    }

    /// Execute once, reserve the next phase for physics, then publish all results.
    fn finish_tick(&mut self, tick_delta: f64) {
        if self.stopped() {
            return;
        }
        let command_start = Instant::now();
        for edit in std::mem::take(&mut self.editor_edits) {
            let removals = RenderCommand::remove_hierarchy(
                &self.world,
                self.world.allocator.alive_entity_ids(),
            );
            self.editor_sequence = edit.sequence;
            let result = super::editor::apply_editor_batch(&mut self.world, &edit.batch);
            if result.is_ok() {
                self.physics.invalidate();
                self.render_cmds.extend(removals);
                self.render_cmds.extend(RenderCommand::upsert_hierarchy(
                    &self.world,
                    self.world.allocator.alive_entity_ids(),
                ));
            }
            let reply = match result {
                Ok(created) => super::editor::EditorReply {
                    sequence: edit.sequence,
                    created,
                    error: None,
                },
                Err(error) => super::editor::EditorReply {
                    sequence: edit.sequence,
                    created: Default::default(),
                    error: Some(format!("{error:#}")),
                },
            };
            let _ = edit.reply.try_send(reply);
        }
        self.timings.commands_ms = super::performance::elapsed(command_start);
        self.profile.mark("Commands");
        self.watchdog.phase("physics", "");
        let physics_start = Instant::now();
        // Input/events -> synchronous scripts and editor commands -> physics -> presentation.
        // Rendering never advances this clock.
        match self.physics.step(&mut self.world, tick_delta) {
            Ok(changed) => {
                if self.mode == RuntimeMode::Client {
                    self.render_cmds
                        .extend(crate::script::RenderCommand::upsert_hierarchy(
                            &self.world,
                            changed,
                        ));
                }
            }
            Err(error) => tracing::error!(%error,"physics tick failed"),
        }
        for event in self.physics.take_events() {
            let message = EngineMessage::PhysicsEvent { event };
            for loaded in self.registry.iter() {
                let id = &loaded.manifest.meta.id;
                if self.physics.subscribers.contains(id) {
                    self.script_host.send(id, &message, &mut self.debug);
                }
            }
        }
        self.timings.physics_ms = super::performance::elapsed(physics_start);
        self.profile.mark("Physics");
        self.changed = true;
        self.watchdog.phase("publish", "");
        let presentation_start = Instant::now();
        self.publish();
        self.timings.presentation_ms = super::performance::elapsed(presentation_start);
        self.profile.mark("Publish");
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn publish(&mut self) {
        if !self.changed {
            return;
        }
        self.changed = false;
        if self.mode == RuntimeMode::Server {
            self.render_cmds.clear();
            self.client_commands.clear();
            return;
        }
        self.collect_pose_updates();
        if self.editor_published.elapsed() >= Duration::from_millis(33)
            && let Ok(mailbox) = self.shared.editor_snapshot.lock()
            && let Some(mailbox) = mailbox.as_ref().and_then(std::sync::Weak::upgrade)
            && let Ok(mut slot) = mailbox.lock()
        {
            self.editor_published = Instant::now();
            *slot = Some(super::editor_transport::EditorSnapshot {
                world: self.world.clone(),
                camera: self.main_camera,
                sequence: self.editor_sequence,
            });
        }
        let now = Instant::now();
        static ARRIVAL_TIMES: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            std::env::var_os("WHATEVER_DISABLE_FIXED_PRESENTATION").is_some()
        });
        // Account for the snapshot itself. On a large scene this can take
        // longer than either scripting or physics, even on a quiet tick.
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let world = self.world.render_snapshot();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let world = self.world.clone();
        let render_cmds = self
            .render_cmds
            .drain(..)
            .map(|command| (command.key(), command))
            .collect();
        if *ARRIVAL_TIMES {
            self.motion.capture(&self.world, self.main_camera, now);
        } else {
            self.motion.capture_fixed(
                &self.world,
                self.main_camera,
                self.clock.next,
                self.clock.interval,
                Instant::now(),
            );
        }
        let update = Presentation {
            tick_number: self.tick_number,
            #[cfg(not(target_arch = "wasm32"))]
            motion: self.motion.clone(),
            world,
            main_camera: self.main_camera,
            ticks_per_second: self.tick_meter.record(now),
            editor_sequence: self.editor_sequence,
            render_cmds,
            events: std::mem::take(&mut self.events),
            client_commands: std::mem::take(&mut self.client_commands),
        };
        if let Ok(mut slot) = self.shared.presentation.lock() {
            if let Some(previous) = slot.as_mut() {
                previous.merge(update);
            } else {
                *slot = Some(update);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "requires a GPU and a scripted WHATEVER_GRAPHICS_PROJECT fixture"]
    fn benchmark_graphics_project() -> anyhow::Result<()> {
        use crate::{debug::DebugConfig, runtime::LaunchOptions};
        let Some(dir) = std::env::var_os("WHATEVER_GRAPHICS_PROJECT") else {
            return Ok(());
        };
        let root = std::path::PathBuf::from(dir);
        let log = std::fs::File::create(root.join("benchmark.log"))?;
        let game = LoadedGame::load(
            &LaunchOptions {
                project: Some(root.join("whatever.wproject")),
                mode: Some(RuntimeMode::Client),
                ..Default::default()
            },
            &DebugConfig::from_args(&[]),
            &root,
            Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
        )?;
        let (_tx, rx) = mpsc::channel();
        let mut sim = Simulation::with_audio(
            game,
            Arc::new(Shared::default()),
            rx,
            AudioManager::headless(),
        )?;
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .try_init();
        sim.initialize_scripts();
        crate::renderer::graphics::benchmark::run(&root, || {
            sim.tick();
            anyhow::ensure!(
                sim.script_host.is_ready("core"),
                "client failed on tick {}",
                sim.tick_number
            );
            Ok(sim.world.graphics.clone())
        })
    }

    #[test]
    #[ignore = "uses the embedded client VM"]
    fn physics_playground_project_starts_and_moves_from_analog_input() -> anyhow::Result<()> {
        use crate::{debug::DebugConfig, runtime::LaunchOptions};
        let root = crate::development_root().join("games/physics_demo");
        let log =
            std::env::temp_dir().join(format!("whatever-playground-{}.log", std::process::id()));
        let writer = Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(
            std::fs::File::create(&log)?,
        )));
        let game = LoadedGame::load(
            &LaunchOptions {
                project: Some(root.join("whatever.wproject")),
                ..Default::default()
            },
            &DebugConfig::from_args(&[]),
            &root,
            writer,
        )?;
        let shared = Arc::new(Shared::default());
        let (_tx, rx) = mpsc::channel();
        let mut sim = Simulation::with_audio(game, shared.clone(), rx, AudioManager::headless())?;
        let initial = sim
            .initial_scene
            .as_ref()
            .context("startup scene missing")?;
        let player = EntityId::parse(&initial.script_ids["player"]).context("missing player")?;
        assert!(shared.presentation.lock().expect("presentation").is_none());
        sim.tick();
        anyhow::ensure!(sim.main_camera.is_some() && !sim.stopped());
        assert_eq!(
            shared
                .presentation
                .lock()
                .expect("presentation")
                .as_ref()
                .and_then(|frame| frame.main_camera),
            sim.main_camera
        );
        let before = sim.world.transforms[&player.index].position[0];
        shared
            .input
            .lock()
            .expect("input")
            .controllers
            .update_console_pad(true, 0, [0.575, 0.0, 0.0, 0.0, 0.0, 0.0]);
        for _ in 0..15 {
            sim.tick();
        }
        let distance = sim.world.transforms[&player.index].position[0] - before;
        assert!(
            (0.3..0.7).contains(&distance),
            "half-speed analog movement: {distance}"
        );
        drop(sim);
        std::fs::remove_file(log)?;
        Ok(())
    }

    fn empty_client() -> (Simulation, mpsc::Sender<RuntimeCommand>, std::path::PathBuf) {
        use crate::{debug::DebugConfig, runtime::LaunchOptions};
        let directory = std::env::temp_dir().join(format!(
            "whatever-editor-tick-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(directory.join("core")).expect("fixture");
        std::fs::write(
            directory.join("core/mod.toml"),
            "[game]\nid='editor_tick_fixture'\ntick_rate=60\n[mod]\nid='core'\nname='Editor Fixture'\nversion='1.0.0'\n[assets]\nroot='.'\n",
        )
        .expect("manifest");
        let log = std::fs::File::create(directory.join("fixture.log")).expect("log");
        let game = LoadedGame::load(
            &LaunchOptions {
                mode: Some(RuntimeMode::Client),
                mods: Some(directory.clone()),
                ..Default::default()
            },
            &DebugConfig::from_args(&[]),
            &directory,
            Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
        )
        .expect("game");
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel();
        let simulation =
            Simulation::with_audio(game, shared, rx, AudioManager::headless()).expect("simulation");
        (simulation, tx, directory)
    }

    fn boot_graphics_fixture(sim: &mut Simulation) -> anyhow::Result<()> {
        let system = sim
            .script_host
            .runtime
            .as_ref()
            .is_some_and(|vm| vm.uses_jsc());
        let package = crate::script::compile_with_packs(&sim.registry, "core", system, None)?;
        sim.script_host
            .register("core", package, "index.ts", RuntimeMode::Client)?;
        sim.run_script("core", true)?;
        Ok(())
    }

    #[test]
    fn graphics_reference_registers_its_wgsl_and_passes() -> anyhow::Result<()> {
        let reference = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/scripting/graphics.md"),
        )?;
        let block = |lang: &str| {
            reference
                .split_once(&format!("```{lang}"))
                .and_then(|(_, tail)| tail.split_once("```"))
                .map(|(body, _)| body)
                .context("graphics snippet")
        };
        let (mut sim, _tx, directory) = empty_client();
        let root = directory.join("core");
        std::fs::create_dir_all(root.join("shaders"))?;
        std::fs::write(root.join("shaders/tiles.wgsl"), block("wgsl")?)?;
        std::fs::write(root.join("index.ts"), block("ts")?)?;
        boot_graphics_fixture(&mut sim)?;
        drop(sim);
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn graphics_sdk_keeps_subviews_and_rejects_stale_handles() -> anyhow::Result<()> {
        let (mut sim, _tx, directory) = empty_client();
        let root = directory.join("core");
        std::fs::write(
            root.join("index.ts"),
            r#"
          import { Graphics } from "@whatever-engine/api";
          if (!Graphics.available()) throw Error("missing graphics");
          const bytes = new Uint8Array([5,1,2,3,4,6]);
          const buf = Graphics.createBuffer({size:4, data:bytes.subarray(1,5)});
          const image = Graphics.createTexture({width:2,height:2});
          image.writeRegion({x:1,y:0,width:1,height:1},bytes.subarray(1,5));
          const surface = Graphics.createSurface({name:"core:display",texture:image,sampler:Graphics.createSampler()});
          if(surface.name!=="core:display") throw Error("missing surface");
          let errors=0;
          try {image.destroy()} catch {errors++}
          surface.destroy();
          image.destroy();
          const target = Graphics.createRenderTarget({width:32,height:32});
          const pass = Graphics.createRenderPass({color:target,draws:[],update:"manual"});
          pass.invalidate();
          pass.setEnabled(false);
          pass.setDraws([]);
          try {target.destroy()} catch {errors++}
          try {buf.write(bytes)} catch {errors++}
          pass.destroy();
          target.destroy();
          target.destroy();
          try {pass.invalidate()} catch {errors++}
          if(errors!==4 || !pass.destroyed) throw Error("invalid graphics lifetime");
        "#,
        )?;
        boot_graphics_fixture(&mut sim)?;
        assert_eq!(
            sim.world.graphics.test_bytes("core", 1),
            Some([1, 2, 3, 4].as_slice())
        );
        drop(sim);
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn typed_collider_sweeps_and_character_motion() -> anyhow::Result<()> {
        let (mut sim, _tx, directory) = empty_client();
        std::fs::write(
            directory.join("core/index.ts"),
            r#"
          import { BuiltInComponents as B, Scene, Physics as P } from "@whatever-engine/api";
          const floor=Scene.createEntity().setComponent(new B.Transform())
            .setComponent(new P.Collider({body:null,shape:P.Shape.sphere(0.1)}));
          const v=new Float32Array([0,-4,0,-4, 4,0,-4, -4,0,4, 4,0,4, 0]).subarray(1,13);
          const t=new Uint32Array([0,2,1,1,2,3]);
          floor.setColliderGeometry(v,t);
          const world=P.world(), ball=P.Shape.sphere(0.5);
          const sweep=()=>world.castShape([1,2,0],ball,[0,-3,0]);
          const hit=sweep();
          if(!hit || Math.abs(hit.fraction-0.5)>0.01 || hit.normal[1]<0.99 || Math.abs(hit.point[1])>0.01)
            throw Error("bad sweep "+JSON.stringify(hit));
          if(world.castShape([1,2,0],ball,[0,-3,0],{excludeCollider:floor})) throw Error("bad filter");
          const m=world.moveCharacter([1,2,0],ball,[0,-3,0],1/60);
          if(!m.grounded || Math.abs(m.translation[1]+1.49)>0.02 || !m.normals.length) throw Error("bad motion "+JSON.stringify(m));
          let errors=0;
          t[0]=4;
          try {floor.setColliderGeometry(v,t)} catch {errors++}
          t[0]=0;
          try {world.moveCharacter([1,2,0],ball,[0,-3,0],0)} catch {errors++}
          if(errors!==2 || !sweep()) throw Error("invalid update");
          for(let i=1;i<v.length;i+=3) v[i]=-5;
          floor.setColliderGeometry(v,t);
          if(sweep()) throw Error("stale query");
        "#,
        )?;
        boot_graphics_fixture(&mut sim)?;
        drop(sim);
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn typed_geometry_is_atomic_and_preserves_live_materials() -> anyhow::Result<()> {
        let (mut sim, _tx, directory) = empty_client();
        std::fs::write(
            directory.join("core/index.ts"),
            r#"
          import { BuiltInComponents as B, Scene } from "@whatever-engine/api";
          const entity = Scene.createEntity().setComponent(new B.Transform());
          const v = new Float32Array(26).subarray(1,25);
          v[8] = 1;
          v[17] = 1;
          const t = new Uint32Array([9,0,1,2,9]).subarray(1,4);
          let errors=0;
          try {entity.setMeshGeometry(v,t)} catch {errors++}
          entity.setComponent(new B.MeshRenderer({shader:"core://mesh.wgsl",castShadows:true}));
          const live = entity.getComponent(B.MeshRenderer)!;
          if(live.geometry) throw Error("unexpected mesh");
          entity.setMeshGeometry(v,t,true);
          if(live.geometry?.vertices[1][0]!==1) throw Error("stale geometry");
          v[8]=2;
          entity.setMeshGeometry(v,t,true);
          v[8]=NaN;
          try {entity.setMeshGeometry(v,t)} catch {errors++}
          v[8]=3;
          t[1]=3;
          try {entity.setMeshGeometry(v,t)} catch {errors++}
          const saved=entity.copyComponent(B.MeshRenderer)!;
          if(errors!==3 || saved.geometry?.vertices[1][0]!==2 ||
             !saved.geometry.doubleSided || !saved.castShadows || saved.shader!=="core://mesh.wgsl")
            throw Error("bad mesh update");
        "#,
        )?;
        boot_graphics_fixture(&mut sim)?;
        drop(sim);
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn typed_poses_are_live_before_render_updates_are_collected() -> anyhow::Result<()> {
        use serde_json::json;
        let (mut sim, _tx, directory) = empty_client();
        let parent = sim.world.create_entity();
        let child = sim.world.create_entity();
        sim.world.set_parent(child, Some(parent));
        let write = |sim: &mut Simulation, id: EntityId, field, values| {
            sim.typed_call(
                "core",
                HostRequest::Pose {
                    entity: id.to_string(),
                    field,
                    values,
                },
            )
        };
        // Move creates the initial transforms even on entities with no pose.
        write(&mut sim, parent, 0, [1., 0., 0., 0.])?;
        write(&mut sim, child, 0, [2., 0., 0., 0.])?;
        sim.world.set_component(
            &child,
            "core:mesh_renderer",
            json!({"mesh":"core://cube.obj","shader":"core://mesh.wgsl"}),
        );
        assert_eq!(
            sim.world.script_world_pose(child).context("pose")?.position[0],
            3.
        );
        write(&mut sim, parent, 0, [8., 0., 0., 0.])?;
        assert_eq!(
            sim.world
                .script_world_pose(child)
                .context("moved")?
                .position[0],
            10.
        );
        write(&mut sim, parent, 2, [0., 1., 0., 0.])?;
        assert_eq!(
            sim.world
                .script_world_pose(child)
                .context("turned")?
                .position[0],
            6.
        );
        write(&mut sim, child, 1, [1., 0., 0., 0.])?;
        assert!(sim.render_cmds.is_empty());
        sim.collect_pose_updates();
        sim.collect_pose_updates();
        assert!(matches!(sim.render_cmds.as_slice(),
            [RenderCommand::UpsertMesh { entity_idx }] if *entity_idx == child.index));
        sim.render_cmds.clear();
        write(&mut sim, child, 3, [0.8, 1., 1., 0.])?;
        sim.world.set_enabled(&parent, false);
        sim.collect_pose_updates();
        assert!(matches!(sim.render_cmds.as_slice(),
            [RenderCommand::RemoveMesh { entity_idx }] if *entity_idx == child.index));
        sim.render_cmds.clear();
        write(&mut sim, child, 0, [1., 0., 0., 0.])?;
        sim.world.destroy_entity(child);
        let replacement = sim.world.create_entity();
        assert_eq!(child.index, replacement.index);
        assert_ne!(child, replacement);
        sim.collect_pose_updates();
        assert!(sim.render_cmds.is_empty());
        drop(sim);
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires the bundled host; run in editor/runtime CI"]
    fn editor_controls_apply_before_physics_and_publish_live_values() {
        use serde_json::json;
        let (mut simulation, tx, directory) = empty_client();
        let shared = Arc::clone(&simulation.shared);
        let id = simulation.world.create_entity();
        simulation.world.set_component(
            &id,
            "core:transform",
            json!({"position":[0,10,0],"rotation":[0,0,0,1],"scale":[1,1,1]}),
        );
        for (kind, value) in [
            ("core:rigid_body", json!({"type":"dynamic"})),
            (
                "core:collider",
                json!({"shape":{"type":"box","size":[1,1,1]}}),
            ),
        ] {
            let value = simulation
                .physics
                .normalize_component(&mut simulation.world, id, kind, value)
                .expect("component");
            assert!(simulation.world.set_component(&id, kind, value));
        }
        let (reply, answer) = mpsc::sync_channel(1);
        tx.send(RuntimeCommand::Editor(
            super::super::editor::EditorControl {
                sequence: 7,
                batch: super::super::editor::EditorBatch {
                    edits: vec![super::super::editor::EntityEdit {
                        id: id.to_string(),
                        name: Some("Live body".into()),
                        enabled: None,
                        tags: None,
                        components: std::collections::BTreeMap::from([(
                            "core:transform".into(),
                            vec![super::super::editor::ValueEdit {
                                path: vec!["position".into(), "1".into()],
                                value: Some(json!(7)),
                            }],
                        )]),
                    }],
                    ..Default::default()
                },
                reply,
            },
        ))
        .expect("request");
        tx.send(RuntimeCommand::Ready).expect("ready");
        simulation.controls();
        simulation.tick();
        assert!(
            answer
                .recv_timeout(Duration::from_secs(1))
                .expect("reply")
                .error
                .is_none()
        );
        let update = shared
            .presentation
            .lock()
            .expect("snapshot")
            .take()
            .expect("published");
        assert_eq!(update.world.names[&id.index], "Live body");
        let y = update.world.transforms[&id.index].position[1];
        assert!(
            y < 7.0 && y > 6.9,
            "physics should step the edited pose before publication: {y}"
        );
        assert!(update.world.rigid_body_states.contains_key(&id.index));
        drop(simulation);
        std::fs::remove_dir_all(directory).expect("cleanup");
    }
    #[test]
    #[ignore = "runs the complete embedded client runtime; run in the mod-runtime CI job"]
    fn client_ticks_without_redraws_or_audio_hardware() {
        use crate::{debug::DebugConfig, runtime::LaunchOptions};
        let directory = std::env::temp_dir().join(format!(
            "whatever-client-worker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(directory.join("core/assets")).expect("fixture");
        // Asset validation still runs even though this fixture never renders them.
        std::fs::write(directory.join("core/assets/unused.png"), b"fixture").expect("texture");
        std::fs::write(directory.join("core/assets/unused.wgsl"), b"// fixture").expect("shader");
        std::fs::write(
            directory.join("core/mod.toml"),
            "[game]\nid='client_worker_fixture'\ntick_rate=100\n[mod]\nid='core'\nname='Fixture'\nversion='1.0.0'\n[script]\nentry='index.ts'\n",
        )
        .expect("manifest");
        std::fs::write(directory.join("core/index.ts"),r#"
import {Engine,Scene,BuiltInComponents} from "@whatever-engine/api";
let entity, ticks=0, pausedAt;
Engine.on("suspending",()=>{pausedAt=ticks;});
Engine.on("resumed",()=>{if(pausedAt===ticks)Engine.setFpsCap(17);});
Engine.setFpsCap(1);
Engine.on("init",()=>{
    entity=Scene.createEntity();
    entity.setComponent(new BuiltInComponents.SpriteRenderer({texture:"core://unused.png",shader:"core://unused.wgsl"}));
});
Engine.on("tick",({tickNumber})=>{
    ticks++;
    if(entity)entity.setComponent(new BuiltInComponents.Transform({position:[tickNumber,0,0],rotation:[0,0,0,1],scale:[1,1,1]}));
});
"#).expect("script");
        std::fs::create_dir_all(directory.join("core/scenes")).expect("scenes");
        std::fs::write(
            directory.join("core/scenes/console.wscene"),
            r#"{
            "version":1,"entities":[{"name":"Console spawn","components":{
                "core:transform":{"position":[1,2,3],"rotation":[0,0,0,1],"scale":[1,1,1]},
                "core:sprite_renderer":{"texture":"core://unused.png","shader":"core://unused.wgsl"}
            }}]
        }"#,
        )
        .expect("console scene");
        let log = std::fs::File::create(directory.join("test.log")).expect("log");
        let game = LoadedGame::load(
            &LaunchOptions {
                mode: Some(RuntimeMode::Client),
                mods: Some(directory.clone()),
                ..Default::default()
            },
            &DebugConfig::from_args(&[]),
            &directory,
            Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
        )
        .expect("game");
        let shared = Arc::new(Shared::default());
        struct Stop(Arc<Shared>);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.stop.store(true, Ordering::Relaxed);
            }
        }
        let _stop = Stop(Arc::clone(&shared));
        let (tx, rx) = mpsc::channel();
        let (initialized, startup) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::spawn(move || {
            let simulation =
                Simulation::with_audio(game, worker_shared, rx, AudioManager::headless())?;
            let _ = initialized.send(());
            simulation.run()
        });
        // Cold VM compilation can take longer than the tick deadline on debug
        // runners. Bound startup separately and only then allow the first tick.
        startup
            .recv_timeout(Duration::from_secs(60))
            .expect("client worker must initialize before the no-redraw test");
        tx.send(RuntimeCommand::Ready).expect("ready");
        // Leave the presentation mailbox unread: there is no renderer or redraw loop.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut advanced = false;
        while Instant::now() < deadline {
            if let Ok(slot) = shared.presentation.lock() {
                advanced = slot
                    .as_ref()
                    .and_then(|frame| frame.world.transforms.get(&0))
                    .is_some_and(|transform| transform.position[0] >= 10.0);
            }
            if advanced || worker.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        tx.send(RuntimeCommand::Suspended(true, None))
            .expect("suspend");
        std::thread::sleep(Duration::from_millis(100));
        tx.send(RuntimeCommand::Suspended(false, None))
            .expect("resume");
        tx.send(RuntimeCommand::LoadScene {
            path: "core://console".into(),
            request_id: "console_load_test".into(),
        })
        .expect("load scene");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut loaded = false;
        while Instant::now() < deadline {
            if let Ok(slot) = shared.presentation.lock() {
                loaded = slot.as_ref().is_some_and(|frame| {
                    frame
                        .world
                        .names
                        .values()
                        .any(|name| name == "Console spawn")
                        && frame.events.iter().any(|(_, message)| {
                            matches!(message,
                            ScriptMessage::CommandResponse {request_id, error: None, ..}
                            if request_id == "console_load_test")
                        })
                });
            }
            if loaded || worker.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        shared.stop.store(true, Ordering::Relaxed);
        worker
            .join()
            .expect("worker did not panic")
            .expect("runtime completed");
        assert!(
            advanced,
            "client simulation must advance with a 1 FPS cap and zero redraws"
        );
        assert!(
            loaded,
            "console scene load must publish world and response without redraws: {:?}",
            shared
                .presentation
                .lock()
                .expect("snapshot")
                .as_ref()
                .map(|frame| &frame.events)
        );
        let frame = shared
            .presentation
            .lock()
            .expect("mailbox")
            .take()
            .expect("snapshot");
        assert_eq!(
            frame.render_cmds.len(),
            2,
            "render updates should coalesce while frames are paused"
        );
        assert!(
            frame
                .client_commands
                .iter()
                .any(|command| matches!(command, ScriptMessage::SetFpsCap { fps: Some(1.0) }))
        );
        assert!(
            frame
                .client_commands
                .iter()
                .any(|command| matches!(command, ScriptMessage::SetFpsCap { fps: Some(17.0) })),
            "resume handler ran with no intervening ticks"
        );
        assert_eq!(frame.world.transforms[&1].position, [1.0, 2.0, 3.0]);

        // Registration validation belongs to the worker, even if no client redraws
        // ever consume the registry events.
        std::fs::write(
            directory.join("core/index.ts"),
            r#"
            import {Console} from "@whatever-engine/api";
            Console.register({name:"scene",handler:()=>"must not run"});
        "#,
        )
        .expect("colliding script");
        let log = std::fs::File::create(directory.join("collision.log")).expect("log");
        let game = LoadedGame::load(
            &LaunchOptions {
                mode: Some(RuntimeMode::Client),
                mods: Some(directory.clone()),
                ..Default::default()
            },
            &DebugConfig::from_args(&[]),
            &directory,
            Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
        )
        .expect("collision game");
        shared.stop.store(false, Ordering::Relaxed);
        let (_tx, rx) = mpsc::channel();
        let mut simulation =
            Simulation::with_audio(game, Arc::clone(&shared), rx, AudioManager::headless())
                .expect("client simulation");
        simulation.tick();
        assert!(simulation.stopped());
        assert!(
            simulation
                .fatal_error
                .as_deref()
                .is_some_and(|error| error.contains("core:scene"))
        );
        assert!(
            simulation
                .run()
                .expect_err("fatal registration")
                .to_string()
                .contains("core:scene")
        );
        std::fs::remove_dir_all(&directory).expect("cleanup fixture");
    }
}
