use whatever_engine::script::ipc::InputMode;
mod bootstrap;
#[cfg(windows)]
mod cursor;
mod frame_acquirer;
mod input;
mod profiler;
pub use bootstrap::ClientBootstrap;
use bootstrap::ClientSurface;
use frame_acquirer::FrameAcquirer;
use input::InputState;
use std::{fs::File, io::Write, sync::Arc, time::Instant};
use whatever_engine::console::{ConsoleAction, DevConsole};
use whatever_engine::debug::DebugLogger;
use whatever_engine::ecs::{EntityId, World};
use whatever_engine::logging::LogMirror;
use whatever_engine::mods::ModRegistry;
use whatever_engine::profiler::Track;
use whatever_engine::renderer::{
    AcquiredFrame, EguiOutput, Renderer, WgpuContext, collect_lights, view_proj_from_entity,
};
use whatever_engine::runtime::{LoadedGame, SimulationHandle};
use whatever_engine::script::ipc::ScriptMessage;
use whatever_engine::vfs::VfsHandle;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};
struct FrameReport {
    profile: Track,
    receive_ms: f64,
    motion_ms: f64,
    sync_ms: f64,
    cpu_ms: f64,
    frame_vsync: bool,
    motion: Instant,
    camera_pos: Option<glam::Vec3>,
}

pub struct Engine {
    profiler: profiler::Profiler,
    pending_report: Option<FrameReport>,
    trace: Option<File>,
    trace_camera: Option<Instant>,
    presented_tick: u64,
    debug: DebugLogger,
    debug_mirror: Arc<std::sync::Mutex<Vec<String>>>,
    log_mirror: LogMirror,
    game_name: String,
    has_snapshot: bool,
    opening: whatever_engine::renderer::OpeningScene,
    vfs: VfsHandle,
    registry: Arc<ModRegistry>,
    simulation: SimulationHandle,
    editor_link: Option<whatever_engine::runtime::EditorClient>,
    input: InputState,
    gamepads: whatever_platform::gamepad::Gamepads,
    suspended: bool,
    focused: bool,
    #[cfg(windows)]
    embedded_cursor: Arc<cursor::EmbeddedCursor>,
    last_frame: Instant,
    fps_meter: whatever_engine::presentation::RateMeter,
    frame_clock: whatever_engine::presentation::FrameClock,
    frame_acquirer: Option<FrameAcquirer>,
    pending_resize: Option<PhysicalSize<u32>>,
    motion: whatever_engine::presentation::MotionHistory,
    rendered_poses: whatever_engine::renderer::RenderPoses,
    fps_cap: Option<f64>,
    vsync: bool,
    renderer: Option<Renderer>,
    window: Option<Arc<Window>>,
    world: World,
    main_camera: Option<EntityId>,
    ticks_per_second: f32,
    console: DevConsole,
    debug_overlay: bool,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    should_quit: bool,
}
impl Engine {
    fn with_progress(
        game: LoadedGame,
        log_mirror: LogMirror,
        progress: whatever_engine::runtime::StartupProgress,
    ) -> anyhow::Result<Self> {
        let debug = game.debug.clone();
        let debug_mirror = debug.console_mirror();
        let game_name = game.meta.game.name.clone();
        let vfs = Arc::clone(&game.vfs);
        let registry = Arc::clone(&game.registry);
        let simulation = SimulationHandle::spawn_with_progress(game, progress)?;
        let editor_link = whatever_engine::runtime::EditorClient::connect(
            simulation.commands.clone(),
            &simulation.shared,
        )?;
        let trace = std::env::var_os("WHATEVER_FRAME_TRACE")
            .map(File::create_new)
            .transpose()?;
        Ok(Self {
            profiler: profiler::Profiler::new(&game_name),
            trace,
            trace_camera: std::env::var_os("WHATEVER_TRACE_CAMERA").map(|_| Instant::now()),
            presented_tick: 0,
            editor_link,
            debug,
            debug_mirror,
            log_mirror,
            game_name,
            has_snapshot: false,
            opening: Default::default(),
            vfs,
            registry,
            simulation,
            input: InputState::new(),
            gamepads: whatever_platform::gamepad::Gamepads::default(),
            suspended: false,
            focused: true,
            #[cfg(windows)]
            embedded_cursor: Arc::default(),
            last_frame: Instant::now(),
            fps_meter: Default::default(),
            frame_clock: Default::default(),
            frame_acquirer: None,
            pending_resize: None,
            pending_report: None,
            motion: Default::default(),
            rendered_poses: Default::default(),
            fps_cap: None,
            vsync: true,
            renderer: None,
            window: None,
            world: World::new(),
            main_camera: None,
            ticks_per_second: 0.0,
            console: DevConsole::new(),
            debug_overlay: false,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            should_quit: false,
        })
    }
    fn attach(&mut self, surface: ClientSurface) -> anyhow::Result<()> {
        let ClientSurface {
            window,
            renderer,
            ctx,
            state,
        } = surface;
        self.frame_acquirer = Some(FrameAcquirer::spawn(&renderer.ctx, window.clone())?);
        self.egui_ctx = ctx;
        self.egui_state = Some(state);
        self.renderer = Some(renderer);
        self.window = Some(window.clone());
        self.sync_viewport();
        self.set_cursor_captured(false);
        self.focused = window.has_focus();
        self.simulation.set_focused(self.focused);
        self.sync_input();
        self.debug.window("player ready");
        window.request_redraw();
        Ok(())
    }
    fn next_frame(&mut self) -> anyhow::Result<Option<AcquiredFrame>> {
        let (Some(renderer), Some(acquirer)) = (&mut self.renderer, &mut self.frame_acquirer)
        else {
            return Ok(None);
        };
        if acquirer.pending {
            let Some(result) = acquirer.take_ready()? else {
                return Ok(None);
            };
            if let Some(size) = self.pending_resize.take() {
                // wgpu requires all acquired textures to be released before reconfiguration.
                drop(result);
                self.pending_report = None;
                renderer.resize(size.width, size.height);
                self.frame_clock.clear_endpoint();
                return Ok(None);
            }
            let ready = renderer.ctx.resolve_frame(result)?;
            if ready.is_none() {
                renderer.reset_presentation();
                self.frame_clock.clear_endpoint();
                self.pending_report = None;
            }
            return Ok(ready);
        }
        if self.vsync || (renderer.can_stage_frame() && !renderer.follow_up_pending()) {
            Ok(None)
        } else {
            renderer.ctx.acquire_frame()
        }
    }

    fn frame(&mut self, frame: Option<AcquiredFrame>) {
        let frame_start = Instant::now();
        self.profiler.update(&self.simulation.shared.profiling);
        let mut profile = Track::new(self.profiler.recording());
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_profiling(self.trace.is_some() || self.profiler.recording());
        }
        self.last_frame = frame_start;
        let frame_vsync = self.vsync;
        #[cfg(windows)]
        if self.input.mouse_captured
            && std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some()
            && self
                .window
                .as_ref()
                .is_some_and(|w| !cursor::EmbeddedCursor::focused(w))
        {
            self.set_cursor_captured(false);
        }

        if self
            .editor_link
            .as_ref()
            .is_some_and(|link| link.inspecting())
        {
            self.set_cursor_captured(false);
            self.input.keys_pressed.clear();
            self.input.mouse_delta = (0.0, 0.0);
            self.sync_input();
        }
        if let Ok(mut lines) = self.debug_mirror.lock() {
            for line in lines.drain(..) {
                self.console.push_debug_line(line);
            }
        }
        if let Ok(mut entries) = self.log_mirror.lock() {
            for (level, msg) in entries.drain(..) {
                self.console.push_log_line(&level, msg);
            }
        }

        #[cfg(windows)]
        if self.input.mouse_captured
            && std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some()
            && let Err(error) = self.embedded_cursor.confine()
        {
            tracing::warn!("play viewport confinement: {error:#}");
            self.set_cursor_captured(false);
        }
        self.console.fps_cap = self.fps_cap;
        self.console.vsync = self.vsync;

        profile.mark("Input and logs");
        let receive = Instant::now();
        if !self.opening.loading() {
            self.receive_simulation();
        }
        let loading = !self.has_snapshot
            || self.renderer.as_mut().is_some_and(|renderer| {
                self.opening.poll(
                    &self.world,
                    self.main_camera
                        .as_ref()
                        .and_then(|id| self.world.camera_components.get(&id.index)),
                    renderer,
                    &self.vfs,
                    &self.simulation.shared.startup,
                )
            });
        let receive_ms = receive.elapsed().as_secs_f64() * 1000.0;
        profile.mark("Receive world");

        // Compute camera view-projection and position for this frame.
        let no_camera = self.compute_camera_info().0.is_none();

        // Run egui for this frame
        let egui_raw_input =
            if let (Some(state), Some(window)) = (self.egui_state.as_mut(), self.window.as_ref()) {
                Some(state.take_egui_input(window))
            } else {
                None
            };

        let egui_render_data = if let Some(raw_input) = egui_raw_input {
            let egui_ctx = self.egui_ctx.clone();
            let vfs = Arc::clone(&self.vfs);

            let debug = self.debug.shared_switches();
            let show_overlay = self.debug_overlay;
            let overlay_fps = self.console.fps;
            let overlay_tps = self.ticks_per_second;
            let overlay_entities = self.world.allocator.alive_entity_ids().count();
            let overlay_fps_cap = self.fps_cap;
            let overlay_vsync = self.vsync;
            let mut console_action = ConsoleAction::None;
            let panels = whatever_engine::presentation::ScreenPanels::prepare(
                &egui_ctx,
                &self.world,
                vfs.as_ref(),
            );
            profile.mark("UI layout");
            let was_interactive = self.profiler.interactive();
            let full_output = egui_ctx.run(raw_input, |ctx| {
                if loading {
                    bootstrap::splash(ctx, &self.simulation.shared.startup.snapshot(), false);
                    return;
                }
                panels.draw(
                    &ctx.layer_painter(egui::LayerId::background()),
                    ctx.screen_rect(),
                );
                console_action = self.console.render(
                    ctx,
                    &self.registry,
                    vfs.as_ref(),
                    Arc::clone(&debug),
                    &self.world,
                );
                if show_overlay {
                    whatever_engine::presentation::render_debug_overlay(
                        ctx,
                        overlay_fps,
                        overlay_tps,
                        overlay_entities,
                        overlay_fps_cap,
                        overlay_vsync,
                        self.simulation.script_vm_label(),
                    );
                }
                if no_camera {
                    render_no_camera_warning(ctx);
                }
                self.profiler.draw(ctx);
            });
            if self.profiler.interactive() != was_interactive {
                self.console_capture_changed();
            }
            profile.mark("UI draw lists");

            match console_action {
                ConsoleAction::Quit => self.should_quit = true,
                ConsoleAction::SendIpc { mod_id, message } => {
                    self.simulation.send(mod_id, *message);
                }
                ConsoleAction::LoadScene { path, request_id } => {
                    self.simulation.load_scene(path, request_id);
                }
                ConsoleAction::SetFpsCap(cap) => self.set_fps_cap(cap),
                ConsoleAction::SetVsync(enabled) => self.vsync = enabled,
                ConsoleAction::None => {}
            }

            if let (Some(state), Some(window)) = (self.egui_state.as_mut(), self.window.as_ref()) {
                state.handle_platform_output(window, full_output.platform_output);
                // egui-winit calls set_cursor_visible(true) whenever egui
                // outputs a non-None cursor icon, which it does every frame.
                // Re-hide the cursor if we still own it.
                if self.input.mouse_captured {
                    window.set_cursor_visible(false);
                }
            }

            let paint_jobs = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);

            Some((
                paint_jobs,
                full_output.textures_delta,
                full_output.pixels_per_point,
            ))
        } else {
            None
        };

        // Build egui render output (needs renderer dimensions)
        let egui_out = if let (Some((paint_jobs, textures_delta, ppp)), Some(renderer)) =
            (egui_render_data, self.renderer.as_ref())
        {
            Some(EguiOutput {
                paint_jobs,
                textures_delta,
                screen_descriptor: egui_wgpu::ScreenDescriptor {
                    size_in_pixels: [renderer.ctx.config.width, renderer.ctx.config.height],
                    pixels_per_point: ppp,
                },
            })
        } else {
            None
        };

        // Only the client render pass sees these poses. Console, simulation and editor snapshots
        // keep authoritative tick values; all visible objects and the camera share one render time.
        profile.mark("UI tessellation");
        let motion = Instant::now();
        let transforms = self.motion.sample(&self.world, motion);
        let authoritative = std::mem::replace(&mut self.world.transforms, transforms);
        let (camera_vp, camera_pos) = if loading {
            (None, None)
        } else {
            self.compute_camera_info()
        };
        if let Some(renderer) = self.renderer.as_mut() {
            let sync = Instant::now();
            let motion_ms = sync.duration_since(motion).as_secs_f64() * 1000.0;
            profile.mark("Interpolate");
            if !loading {
                self.rendered_poses.sync_profiled(
                    renderer,
                    &self.world,
                    self.vfs.as_ref(),
                    motion,
                    &mut profile,
                );
                renderer.configure_camera(
                    self.main_camera
                        .as_ref()
                        .filter(|_| camera_vp.is_some())
                        .and_then(|id| self.world.camera_components.get(&id.index)),
                );
                profile.mark("Configure camera");
                renderer.update_lighting(collect_lights(&self.world));
            }
            profile.mark("Collect lights");
            let sync_ms = sync.elapsed().as_secs_f64() * 1000.0;

            let direct = frame.is_some();
            let rendered = match frame {
                Some(frame) => renderer.render_acquired(
                    frame,
                    camera_vp,
                    camera_pos,
                    egui_out.as_ref(),
                    self.vfs.as_ref(),
                    None,
                ),
                None => renderer.stage_frame(
                    camera_vp,
                    camera_pos,
                    egui_out.as_ref(),
                    self.vfs.as_ref(),
                ),
            };
            match rendered {
                Err(e) => tracing::error!("render error: {e}"),
                Ok(()) => {
                    profile.append(&mut renderer.cpu.spans);
                    self.pending_report = Some(FrameReport {
                        profile,
                        receive_ms,
                        motion_ms,
                        sync_ms,
                        frame_vsync,
                        motion,
                        camera_pos,
                        cpu_ms: frame_start.elapsed().as_secs_f64() * 1000.,
                    });
                    if direct {
                        self.finish_frame(None);
                    }
                }
            }
        }
        self.world.transforms = authoritative;
    }

    fn finish_frame(&mut self, texture: Option<AcquiredFrame>) {
        let Some(FrameReport {
            mut profile,
            receive_ms,
            motion_ms,
            sync_ms,
            frame_vsync,
            motion,
            camera_pos,
            mut cpu_ms,
        }) = self.pending_report.take()
        else {
            return;
        };
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        if let Some(texture) = texture {
            profile.mark("Wait for surface");
            if let Err(e) = renderer.present_staged(texture) {
                tracing::error!("queue presentation: {e}");
                return;
            }
            cpu_ms += renderer.timings.present_ms;
            profile.mark("Copy and present");
        }
        self.console.fps = self.fps_meter.record(Instant::now());
        if profile.start().is_some() {
            let mut t = renderer.timings.clone();
            t.cpu_ms = cpu_ms;
            t.vsync = frame_vsync;
            t.fps_cap = self.fps_cap;
            let history = self.profiler.history();
            history.frame(t, self.presented_tick, profile, renderer.counters);
            history.join(renderer.gpu_passes());
        }
        if let Ok(mut slot) = self.simulation.shared.frame_timings.lock() {
            let mut sample = renderer.timings.clone();
            sample.cpu_ms = cpu_ms;
            sample.vsync = frame_vsync;
            sample.fps_cap = self.fps_cap;
            *slot = Some(sample);
        }
        if let Some(file) = &mut self.trace {
            let t = &renderer.timings;
            // The trace joins render-thread samples to the actual published world.
            let result = (|| -> std::io::Result<()> {
                writeln!(
                    file,
                    "frame,{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    t.frame_number,
                    self.presented_tick,
                    t.frame_ms,
                    t.acquire_ms,
                    receive_ms,
                    motion_ms,
                    sync_ms,
                    t.encode_ms,
                    t.submit_ms,
                    t.present_ms,
                    t.draw_calls,
                    t.width,
                    t.height,
                    u8::from(frame_vsync),
                    self.fps_cap.unwrap_or_default(),
                    cpu_ms,
                    renderer.mesh_upload_ms,
                    t.unbatched_draw_calls
                )?;
                let scaled = t.width != t.render_width || t.height != t.render_height;
                if scaled
                    || t.upscaler == "fsr3"
                    || t.frame_generator != "off"
                    || t.requested_upscaler.key() == "fsr3"
                {
                    writeln!(
                        file,
                        "upscaler,{},{},{},{}",
                        t.frame_number,
                        t.requested_upscaler.key(),
                        t.upscaler,
                        t.frame_generator
                    )?;
                }
                if scaled || renderer.follow_up_pending() {
                    writeln!(
                        file,
                        "reconstruct,{},{},{},{},{},{}",
                        t.frame_number,
                        t.render_width,
                        t.render_height,
                        t.presented_frames,
                        t.generated_frames,
                        u8::from(renderer.follow_up_pending())
                    )?;
                }
                if let (Some(start), Some(eye)) = (self.trace_camera, camera_pos) {
                    writeln!(
                        file,
                        "view,{},{},{},{},{}",
                        t.frame_number,
                        motion.saturating_duration_since(start).as_secs_f64() * 1000.,
                        eye.x,
                        eye.y,
                        eye.z
                    )?;
                }
                let r = &t.reflections;
                if r.candidates > 0 || r.passes > 0 {
                    writeln!(
                        file,
                        "reflections,{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                        t.frame_number,
                        r.candidates,
                        r.occluded,
                        r.visible,
                        r.planes,
                        r.cached,
                        r.deferred,
                        r.passes,
                        r.pixels,
                        r.draws,
                        r.triangles,
                        r.source_triangles,
                        r.meshes,
                        r.culled_meshes,
                        r.lod_meshes,
                        r.dropped,
                        r.prepare_ms,
                        r.encode_ms
                    )?;
                }
                for (number, ms) in &renderer.scene_gpu_samples {
                    writeln!(file, "gpu,{number},{ms}")?;
                }
                for s in renderer.gpu_passes() {
                    if s.submission != whatever_engine::renderer::Submission::World
                        || s.total_ms.is_none()
                    {
                        continue;
                    }
                    if let Some(ms) = s.reflection_ms {
                        writeln!(file, "reflection_gpu,{},{}", s.frame, ms)?;
                    }
                    writeln!(
                        file,
                        "passes,{},{},{},{}",
                        s.frame, s.scene_ms, s.camera_ms, s.reconstruction_ms
                    )?;
                }
                Ok(())
            })();
            if let Err(error) = result {
                tracing::error!("frame trace failed: {error}");
                self.trace = None;
            }
        }
        // Reconfiguration is legal only once this surface texture is gone.
        renderer.ctx.set_vsync(self.vsync);
    }

    /// Derive a view-projection matrix and world-space camera position from the
    /// current main camera entity.  Returns `(None, None)` if no camera is set,
    /// the entity is stale, or it is missing `core:transform` / `core:camera`.
    fn compute_camera_info(&self) -> (Option<glam::Mat4>, Option<glam::Vec3>) {
        let Some(camera_id) = self.main_camera.as_ref() else {
            return (None, None);
        };
        if !self.world.is_active(camera_id) {
            return (None, None);
        }
        let idx = camera_id.index;
        let Some(transform) = self.world.world_transform(camera_id) else {
            return (None, None);
        };
        let Some(cam) = self.world.camera_components.get(&idx) else {
            return (None, None);
        };
        let Some(aspect) = self.renderer.as_ref().map(|r| r.aspect) else {
            return (None, None);
        };
        let vp = view_proj_from_entity(&transform, cam, aspect);
        let pos = glam::Vec3::from(transform.position);
        (Some(vp), Some(pos))
    }

    fn set_cursor_captured(&mut self, captured: bool) {
        let captured = captured
            && !self.profiler.interactive()
            && std::env::var_os("WHATEVER_BACKGROUND_TEST").is_none();
        if !captured {
            self.input.clear_mouse_buttons();
        }
        #[cfg(windows)]
        if std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some()
            && let Some(window) = &self.window
        {
            let captured = captured && cursor::EmbeddedCursor::focused(window);
            match self.embedded_cursor.capture(window, captured) {
                Ok(()) => self.input.mouse_captured = captured,
                Err(error) => {
                    self.input.mouse_captured = false;
                    window.set_cursor_visible(true);
                    tracing::warn!("cursor capture: {error:#}");
                }
            }
            self.sync_input();
            return;
        }

        self.input.mouse_captured = false;
        if let Some(window) = self.window.as_ref() {
            if captured {
                // Prefer Locked (cursor position frozen, ideal for camera look).
                // Fall back to Confined (cursor stays inside the window) on
                // platforms that don't support Locked.
                match window
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
                {
                    Ok(()) => self.input.mouse_captured = true,
                    Err(error) => tracing::warn!("cursor capture: {error}"),
                }
                window.set_cursor_visible(!self.input.mouse_captured);
            } else {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                window.set_cursor_visible(true);
            }
        }
        self.sync_input();
    }

    fn receive_simulation(&mut self) {
        if self.simulation.is_finished() {
            self.should_quit = true;
        }
        let Some(update) = self.simulation.take_presentation() else {
            return;
        };
        self.has_snapshot = true;
        self.presented_tick = update.tick_number;
        self.world = update.world;
        self.motion = update.motion;
        if self.main_camera != update.main_camera
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.reset_presentation();
        }
        self.main_camera = update.main_camera;
        self.ticks_per_second = update.ticks_per_second;
        for (mod_id, msg) in update.events {
            if let Err(error) = self.console.receive_event(&mod_id, &msg) {
                tracing::error!("command registration: {error}");
                self.should_quit = true;
            }
        }
        for command in update.client_commands {
            if std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some()
                && matches!(
                    command,
                    ScriptMessage::SetWindowSize { .. } | ScriptMessage::SetWindowMode { .. }
                )
            {
                continue;
            }
            match command {
                ScriptMessage::Rumble {
                    id,
                    low,
                    high,
                    duration_ms,
                } if self.focused
                    && !self.suspended
                    && !self.console.is_open
                    && !self.profiler.interactive() =>
                {
                    if let Ok(input) = self.simulation.shared.input.lock() {
                        self.gamepads
                            .rumble(&input.controllers, &id, low, high, duration_ms);
                    }
                }
                ScriptMessage::CloseWindow => self.should_quit = true,
                ScriptMessage::SetInputMode { mode } => {
                    self.input.mode = mode;
                    self.input.mouse_delta = (0., 0.);
                    self.input.pointer.down = false;
                    self.input.pointer.text.clear();
                    self.set_cursor_captured(
                        mode == InputMode::Game
                            && self.focused
                            && !self.console.is_open
                            && !self.suspended,
                    );
                    self.sync_input();
                }
                ScriptMessage::SetWindowTitle { title } => {
                    if let Some(window) = &self.window {
                        window.set_title(&title);
                    }
                }
                ScriptMessage::SetPresentation {
                    upscaler,
                    render_scale,
                    sharpness,
                    frame_generation,
                } => {
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.set_presentation(
                            whatever_engine::renderer::PresentationSettings {
                                upscaler,
                                render_scale,
                                sharpness,
                                frame_generation,
                            },
                        );
                    }
                }
                ScriptMessage::ResetPresentation => {
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.reset_presentation();
                    }
                }
                ScriptMessage::SetWindowSize { width, height } => {
                    if let Some(window) = &self.window {
                        let _ =
                            window.request_inner_size(winit::dpi::PhysicalSize::new(width, height));
                    }
                }
                ScriptMessage::SetWindowMode { mode } => {
                    if let Some(window) = &self.window {
                        let fullscreen = match mode.as_str() {
                            "borderless" => Some(winit::window::Fullscreen::Borderless(None)),
                            "fullscreen" => window
                                .current_monitor()
                                .and_then(|monitor| monitor.video_modes().next())
                                .map(winit::window::Fullscreen::Exclusive)
                                .or(Some(winit::window::Fullscreen::Borderless(None))),
                            _ => None,
                        };
                        window.set_fullscreen(fullscreen);
                    }
                }
                ScriptMessage::SetFpsCap { fps } => self.set_fps_cap(fps),
                ScriptMessage::SetVsync { enabled } => self.vsync = enabled,
                _ => {}
            }
        }
        if let Some(renderer) = self.renderer.as_mut() {
            self.rendered_poses.apply_updates(
                update.render_cmds.into_values(),
                Some(&self.motion),
                renderer,
                &self.world,
                self.vfs.as_ref(),
            );
        }
    }
    fn console_capture_changed(&mut self) {
        self.input.keys_pressed.clear();
        self.input.clear_mouse_buttons();
        self.input.pointer.down = false;
        self.input.pointer.text.clear();
        self.input.mouse_delta = (0., 0.);
        self.set_cursor_captured(
            !self.console.is_open
                && self.focused
                && !self.suspended
                && self.input.mode == InputMode::Game,
        );
        self.sync_input();
    }

    fn sync_viewport(&self) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let refresh = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz());
        let viewport = whatever_engine::script::ipc::Viewport::native(
            size.width,
            size.height,
            window.scale_factor() as f32,
            refresh.map(|r| r as f32 / 1000.),
        );
        if let Ok(mut input) = self.simulation.shared.input.lock() {
            input.viewport = Some(viewport);
        }
    }

    fn sync_input(&mut self) {
        let captured_by_ui = self.console.is_open || self.profiler.interactive();
        if let Ok(mut input) = self.simulation.shared.input.lock() {
            let keys: Vec<String> = if captured_by_ui || self.suspended || !self.focused {
                vec![]
            } else {
                self.input
                    .keys_pressed
                    .iter()
                    .map(|key| format!("{key:?}"))
                    .collect()
            };
            input.unfocused = !self.focused || self.suspended;
            input.console_open = captured_by_ui;
            input.update_keys(keys);
            if let Some(window) = &self.window {
                let size = window.inner_size();
                self.input.sync_pointer(
                    &mut input.pointer,
                    size.width,
                    size.height,
                    self.focused && !self.suspended && !captured_by_ui,
                );
            }
            input.mouse_captured = self.input.mouse_captured && !captured_by_ui;
            if input.mouse_captured {
                input.mouse_buttons = self
                    .input
                    .mouse_buttons
                    .iter()
                    .map(InputState::button_name)
                    .collect();
                input.mouse_buttons_pressed.extend(
                    self.input
                        .mouse_buttons_pressed
                        .drain()
                        .map(|button| InputState::button_name(&button)),
                );
                input.mouse_buttons_released.extend(
                    self.input
                        .mouse_buttons_released
                        .drain()
                        .map(|button| InputState::button_name(&button)),
                );
                input.mouse_buttons_released.sort_unstable();
                input.mouse_buttons_released.dedup();
                input.mouse_buttons.sort_unstable();
                input.mouse_buttons_pressed.sort_unstable();
                input.mouse_buttons_pressed.dedup();
            } else {
                self.input.clear_mouse_buttons();
                input.mouse_buttons.clear();
                input.mouse_buttons_pressed.clear();
                input.mouse_buttons_released.clear();
            }
            let (dx, dy) = self.input.flush_mouse();
            if !input.mouse_captured {
                input.mouse = (0.0, 0.0);
            } else {
                input.mouse.0 += dx;
                input.mouse.1 += dy;
            }
        }
    }

    fn set_fps_cap(&mut self, cap: Option<f64>) {
        match self.frame_clock.set_cap(cap, self.last_frame) {
            Ok(()) => self.fps_cap = cap,
            Err(error) => tracing::warn!("FPS cap: {error}"),
        }
    }
}

fn render_no_camera_warning(ctx: &egui::Context) {
    egui::Area::new(egui::Id::new("no_camera_warning"))
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame {
                fill: egui::Color32::from_rgba_premultiplied(20, 20, 20, 220),
                inner_margin: egui::Margin::same(20),
                corner_radius: egui::CornerRadius::same(8),
                ..Default::default()
            }
            .show(ui, |ui| {
                ui.visuals_mut().override_text_color = Some(egui::Color32::YELLOW);
                ui.label(
                    egui::RichText::new("⚠  No active camera")
                        .font(egui::FontId::proportional(22.0))
                        .strong(),
                );
                ui.add_space(4.0);
                ui.visuals_mut().override_text_color = Some(egui::Color32::from_gray(180));
                ui.label(
                    egui::RichText::new(
                        "Attach core:camera + core:transform to an entity\nand call Engine.setMainCamera(entity.id) to see the scene.",
                    )
                    .font(egui::FontId::proportional(14.0)),
                );
            });
        });
}

#[cfg(windows)]
fn embedded_window_attributes(
    attributes: winit::window::WindowAttributes,
) -> anyhow::Result<winit::window::WindowAttributes> {
    use anyhow::Context;
    use std::num::NonZeroIsize;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindow};
    use winit::raw_window_handle::{RawWindowHandle, Win32WindowHandle};
    let Ok(parent) = std::env::var("WHATEVER_EDITOR_PARENT") else {
        return Ok(attributes);
    };
    let handle = NonZeroIsize::new(parent.parse()?).context("invalid editor window handle")?;
    anyhow::ensure!(
        unsafe { IsWindow(HWND(handle.get() as _)).as_bool() },
        "editor window closed"
    );
    let bounds = std::env::var("WHATEVER_EDITOR_RECT")?
        .split(',')
        .map(str::parse::<i32>)
        .collect::<Result<Vec<_>, _>>()?;
    anyhow::ensure!(
        bounds.len() == 4 && bounds[2] > 0 && bounds[3] > 0,
        "invalid editor viewport bounds"
    );
    // The editor owns this live parent for the entire Play session and kills its child on exit.
    let attributes = unsafe {
        attributes.with_parent_window(Some(RawWindowHandle::Win32(Win32WindowHandle::new(handle))))
    };
    Ok(attributes
        .with_decorations(false)
        .with_resizable(false)
        .with_position(winit::dpi::PhysicalPosition::new(bounds[0], bounds[1]))
        .with_inner_size(winit::dpi::PhysicalSize::new(
            bounds[2] as u32,
            bounds[3] as u32,
        )))
}

impl ApplicationHandler for Engine {
    fn suspended(&mut self, _: &ActiveEventLoop) {
        if self.suspended {
            return;
        }
        self.suspended = true;
        self.set_cursor_captured(false);
        self.input = Default::default();
        if let Ok(mut input) = self.simulation.shared.input.lock() {
            self.gamepads.poll(&mut input.controllers, false);
            let controllers = std::mem::take(&mut input.controllers);
            *input = Default::default();
            input.controllers = controllers;
            input.controllers.keys_down.clear();
            input.controllers.keys_up.clear();
        }
        self.simulation.set_suspended(true);
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.suspended {
            if let Ok(mut input) = self.simulation.shared.input.lock() {
                self.gamepads.poll(&mut input.controllers, false);
            }
            self.suspended = false;
            self.simulation.set_suspended(false);
            self.simulation.set_focused(self.focused);
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        if std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some() {
            event_loop.listen_device_events(winit::event_loop::DeviceEvents::Always);
        }
        if self.window.is_some() {
            return;
        }

        let result = ClientSurface::new(event_loop, &self.game_name)
            .and_then(|surface| self.attach(surface));
        if result.is_ok() {
            self.simulation.ready();
        }
        if let Err(error) = result {
            tracing::error!("client window: {error:#}");
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        // Route by ID before editor focus handling or game input. Late
        // destroy/resize events from a closed inspector are harmless.
        if self.window.as_ref().is_none_or(|window| window.id() != id) {
            let interactive = self.profiler.interactive();
            if !self.suspended || matches!(event, WindowEvent::CloseRequested) {
                self.profiler.window_event(id, event);
            }
            if self.profiler.interactive() != interactive {
                self.console_capture_changed();
            }
            return;
        }
        #[cfg(windows)]
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
        ) && std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some()
            && let Some(window) = &self.window
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(handle) = handle.as_raw()
            {
                // Child windows do not receive keyboard focus automatically on a mouse click.
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(
                        windows::Win32::Foundation::HWND(handle.hwnd.get() as _),
                    );
                }
            }
        }
        if self.suspended && !matches!(event, WindowEvent::CloseRequested) {
            return;
        }
        if let WindowEvent::ModifiersChanged(mods) = &event {
            self.profiler.modifiers = mods.state();
        }
        // F2 avoids the Windows Alt+Enter fullscreen shortcut.
        if let WindowEvent::KeyboardInput { ref event, .. } = event
            && let PhysicalKey::Code(code) = event.physical_key
        {
            if code == KeyCode::F3 || (self.profiler.interactive() && code == KeyCode::Escape) {
                if event.state == ElementState::Pressed && !event.repeat {
                    let before = self.profiler.interactive();
                    self.profiler.toggle(code == KeyCode::Escape);
                    if before != self.profiler.interactive() {
                        self.console_capture_changed();
                    }
                }
                return;
            }
            if code == KeyCode::F2 && !self.profiler.interactive() {
                if event.state == ElementState::Pressed && !event.repeat {
                    self.console.toggle();
                    self.console_capture_changed();
                }
                return;
            }
            // F1: toggle debug overlay
            if code == KeyCode::F1 && event.state == ElementState::Pressed && !event.repeat {
                self.debug_overlay = !self.debug_overlay;
                return;
            }
            // Escape: clear autocomplete first, close console only when already clear
            if code == KeyCode::Escape
                && event.state == ElementState::Pressed
                && self.console.is_open
            {
                self.console.escape();
                if !self.console.is_open {
                    self.console_capture_changed();
                }
                return;
            }
        }

        // Feed event to egui
        let egui_consumed =
            if let (Some(state), Some(window)) = (self.egui_state.as_mut(), self.window.as_ref()) {
                state.on_window_event(window, &event).consumed
            } else {
                false
            };

        if self.profiler.interactive()
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::Ime(_)
            )
        {
            return;
        }
        // If console is open and egui handled it, don't propagate to game input
        if self.console.is_open && egui_consumed {
            // Still track physical key state so modifier detection stays accurate
            if let WindowEvent::KeyboardInput { ref event, .. } = event
                && let PhysicalKey::Code(code) = event.physical_key
            {
                match event.state {
                    ElementState::Pressed => self.input.press(code),
                    ElementState::Released => self.input.release(code),
                }
            }
            return;
        }

        match event {
            WindowEvent::Focused(false) => {
                #[cfg(windows)]
                if std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some()
                    && self
                        .window
                        .as_ref()
                        .is_some_and(|w| cursor::EmbeddedCursor::focused(w))
                {
                    return;
                }
                self.focused = false;
                self.profiler.modifiers = Default::default();
                self.simulation.set_focused(false);
                self.set_cursor_captured(false);
                self.input.keys_pressed.clear();
                self.input.mouse_delta = (0.0, 0.0);
            }
            WindowEvent::Focused(true) => {
                self.focused = true;
                self.simulation.set_focused(true);
            }
            WindowEvent::CloseRequested => {
                self.debug.window("window close requested");
                if let Err(error) = self.simulation.shutdown() {
                    tracing::error!("shutdown: {error:#}");
                }
                event_loop.exit();
            }
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => self.sync_viewport(),
            WindowEvent::Resized(size) => {
                self.sync_viewport();
                self.debug
                    .window(&format!("resized to {}x{}", size.width, size.height));
                if self.frame_acquirer.as_ref().is_some_and(|a| a.pending) {
                    self.pending_resize = Some(size);
                } else if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                    self.frame_clock.clear_endpoint();
                }
            }
            WindowEvent::RedrawRequested => {
                // OS redraw requests must obey the same cap as scheduled frames.
                if self.pending_report.is_none() && !self.frame_clock.ready(Instant::now()) {
                    if let Some(deadline) = self.frame_clock.deadline() {
                        event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                    }
                    return;
                }
                match self.next_frame() {
                    Ok(Some(frame)) => {
                        if self.pending_report.is_some() {
                            self.finish_frame(Some(frame));
                        } else if let Some(renderer) =
                            self.renderer.as_mut().filter(|r| r.follow_up_pending())
                        {
                            let endpoint = Instant::now();
                            let acquire_ms = frame.acquire_ms;
                            if let Err(e) = renderer.present_follow_up(frame) {
                                renderer.reset_presentation();
                                tracing::error!("endpoint presentation: {e}");
                            } else if self.profiler.recording() {
                                self.profiler.history().endpoint(
                                    renderer.timings.frame_number,
                                    endpoint.elapsed().as_secs_f64() * 1000.,
                                    acquire_ms,
                                );
                            }
                            self.frame_clock.clear_endpoint();
                            if let Some(file) = &mut self.trace {
                                let t = &renderer.timings;
                                let _ = writeln!(
                                    file,
                                    "endpoint,{},{},{},{:.3}",
                                    t.frame_number,
                                    t.presented_frames,
                                    t.generated_frames,
                                    self.last_frame.elapsed().as_secs_f64() * 1000.
                                );
                            }
                            return;
                        } else {
                            self.frame(Some(frame));
                        }
                        self.frame_clock.complete(self.last_frame);
                        if let Some(r) = self.renderer.as_ref().filter(|r| r.follow_up_pending()) {
                            self.frame_clock.insert_endpoint(
                                self.last_frame,
                                r.timings.frame_ms,
                                self.vsync,
                            );
                        }
                    }
                    Ok(None) => return,
                    Err(error) => {
                        tracing::error!("surface frame: {error:#}");
                        self.should_quit = true;
                    }
                }
                if self.should_quit {
                    self.debug.window("quit command issued");
                    if let Err(error) = self.simulation.shutdown() {
                        tracing::error!("shutdown: {error:#}");
                    }
                    event_loop.exit();
                    self.sync_input();
                    return;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.pointer.x = position.x as f32;
                self.input.pointer.y = position.y as f32;
                self.input.pointer.inside = true;
            }
            WindowEvent::CursorLeft { .. } => self.input.pointer.inside = false,
            WindowEvent::MouseWheel { delta, .. } if self.input.pointing() => {
                self.input.pointer.scroll += match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.,
                };
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed
                    && !self.console.is_open
                    && !self.input.mouse_captured
                    && !self.input.pointing()
                {
                    self.set_cursor_captured(true);
                }
                self.input
                    .mouse_button(button, state == ElementState::Pressed);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if self.suspended {
                    return;
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        if self.input.mode == InputMode::Text
                            && !self.console.is_open
                            && self.focused
                            && let Some(chars) = &event.text
                            && self.input.pointer.text.len() < 1024
                        {
                            self.input
                                .pointer
                                .text
                                .extend(chars.chars().filter(|c| !c.is_control()));
                        }
                        if event.repeat {
                            return;
                        }
                        self.input.press(code);
                        // Escape releases the mouse cursor when captured.
                        if code == KeyCode::Escape && self.input.mouse_captured {
                            self.set_cursor_captured(false);
                        }
                    } else {
                        self.input.release(code);
                    }
                }
            }
            _ => {}
        }
        if self
            .editor_link
            .as_ref()
            .is_some_and(|link| link.inspecting())
        {
            self.set_cursor_captured(false);
            self.input.keys_pressed.clear();
            self.input.mouse_delta = (0.0, 0.0);
        }
        self.sync_input();
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if !self.input.mouse_captured {
                return;
            }
            if self
                .editor_link
                .as_ref()
                .is_some_and(|link| link.inspecting())
            {
                return;
            }
            self.input.accumulate_mouse(dx as f32, dy as f32);
            self.sync_input();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.suspended {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if let (Some(window), Some(renderer)) = (&self.window, &self.renderer) {
            let interactive = self.profiler.interactive();
            self.profiler
                .update_window(event_loop, window, &renderer.ctx);
            if self.profiler.interactive() != interactive {
                self.console_capture_changed();
            }
        }
        if let Ok(mut input) = self.simulation.shared.input.lock() {
            self.gamepads.poll(
                &mut input.controllers,
                self.focused
                    && !self.console.is_open
                    && !self.profiler.interactive()
                    && !self
                        .editor_link
                        .as_ref()
                        .is_some_and(|link| link.inspecting()),
            );
        }
        let Some(acquirer) = self.frame_acquirer.as_ref() else {
            return;
        };
        let poll_deadline = Instant::now() + std::time::Duration::from_millis(8);
        if acquirer.pending {
            // The acquire worker requests a redraw once its result is ready.
            event_loop.set_control_flow(ControlFlow::WaitUntil(poll_deadline));
        } else if self.frame_clock.ready(Instant::now()) {
            event_loop.set_control_flow(ControlFlow::Wait);
            let stage = self
                .renderer
                .as_ref()
                .is_some_and(|r| r.can_stage_frame() && !r.follow_up_pending());
            if self.vsync || stage {
                // wgpu 25 keeps a device fence read lock while DXGI waits
                // for a back buffer. Queue::submit takes the write lock.
                // Put the offscreen work on the GPU *before* asking DXGI
                // for the next image so that the GPU can run during the wait.
                // Even with VSync off, frame-latency throttling can block
                // get_current_texture for most of a GPU frame.
                if stage {
                    self.frame(None);
                }
                if let Some(acquirer) = &mut self.frame_acquirer
                    && let Err(error) = acquirer.request()
                {
                    tracing::error!("surface frame: {error:#}");
                    event_loop.exit();
                }
            } else if let Some(window) = &self.window {
                window.request_redraw();
            }
        } else if let Some(deadline) = self.frame_clock.deadline() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline.min(poll_deadline)));
        }
    }
}

// ---------------------------------------------------------------------------
// Lighting helpers
// ---------------------------------------------------------------------------
