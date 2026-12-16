#![cfg(target_vendor = "uwp")]
//! Console host boundary. The package supplies paths, a DX12 panel and a controller
//! reading. Game code, asset resolution and authoritative simulation stay in the engine.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{CStr, c_char, c_void},
    path::Path,
    ptr,
    sync::{Arc, OnceLock},
    time::Instant,
};
use whatever_engine::{
    ecs::{EntityId, World},
    logging::LogMirror,
    renderer::*,
    runtime::*,
    vfs::VfsHandle,
};
use whatever_platform::{
    NativePlatform, Platform,
    xbox::{SwapChainPanel, set_roots},
};

// UWP games do not inherit an interactive process environment. Opt in
// when building a profiling kit. Regular exports have no GPU readbacks.
const TRACE_FRAMES: bool = option_env!("WHATEVER_XBOX_TRACE").is_some();

struct TextEdit {
    owner: String,
    request_id: String,
    text: String,
    max_length: u32,
}

struct Player {
    edit: Option<TextEdit>,
    registry: Arc<whatever_engine::mods::ModRegistry>,
    switches: whatever_engine::debug::SharedDebugSwitches,
    console: whatever_engine::console::DevConsole,
    ui: egui::Context,
    raw: egui::RawInput,
    debug_overlay: bool,
    clock: whatever_engine::presentation::FrameClock,
    quit: bool,
    renderer: Renderer,
    panel_size: [u32; 2],
    sim: SimulationHandle,
    vfs: VfsHandle,
    world: World,
    camera: Option<EntityId>,
    motion: whatever_engine::presentation::MotionHistory,
    poses: RenderPoses,
    mirror: LogMirror,
    frames: u64,
    ticks: f32,
    rate: whatever_engine::presentation::RateMeter,
    fps: f32,
    display_rate: whatever_engine::presentation::RateMeter,
    display_fps: f32,
    progress: StartupProgress,
    opening: OpeningScene,
}
impl Player {
    unsafe fn open(
        panel: *mut c_void,
        root: &Path,
        local: &Path,
        width: u32,
        height: u32,
        password: Option<&whatever_engine::packing::PackPassword>,
    ) -> Result<Self> {
        ensure!(!panel.is_null(), "missing panel");
        set_roots(root, local)?;
        // Password retries re-enter open on the host UI thread. Keep one log subscriber.
        static LOG: OnceLock<(LogMirror, whatever_engine::logging::SharedLogWriter)> =
            OnceLock::new();
        if LOG.get().is_none() {
            let mirror = LogMirror::default();
            let writer = whatever_engine::logging::init(local, mirror.clone())?;
            let _ = LOG.set((mirror, writer));
        }
        let (mirror, writer) = LOG.get().context("Xbox player logging")?.clone();
        let progress = StartupProgress::default();
        let opts = LaunchOptions {
            mode: Some(RuntimeMode::Client),
            network: whatever_engine::network::NetworkSettings {
                directory: local.join("network"),
                ..Default::default()
            },
            ..Default::default()
        };
        let game = GameSource::open(&opts, root)?.load(
            &whatever_engine::debug::DebugConfig::from_args(&[]),
            writer,
            password,
            &progress,
        )?;
        let shaders = egui_wgpu::wgpu::hal::dx12::xbox_cache::install(root);
        tracing::info!(shaders, "installed Xbox shader bytecode");
        let registry = game.registry.clone();
        let switches = game.debug.shared_switches();
        let vfs = Arc::clone(&game.vfs);
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let context = rt
            .block_on(WgpuContext::with_timestamps(
                NativePlatform::create_surface(unsafe {
                    SwapChainPanel::new(panel, width, height)
                })?,
                TRACE_FRAMES,
            ))
            .context("initialize Xbox swap chain")?;
        let renderer = rt
            .block_on(Renderer::new(context))
            .context("initialize scene renderer")?;
        let sim = SimulationHandle::spawn_with_progress(game, progress.clone())?;
        if let Ok(mut input) = sim.shared.input.lock() {
            input.viewport = Some(whatever_engine::script::ipc::Viewport::native(
                width, height, 1., None,
            ));
        }
        sim.ready();
        Ok(Self {
            registry,
            switches,
            console: whatever_engine::console::DevConsole::new(),
            ui: Default::default(),
            raw: Default::default(),
            debug_overlay: false,
            clock: Default::default(),
            quit: false,
            renderer,
            panel_size: [width, height],
            sim,
            vfs,
            world: World::new(),
            edit: None,
            camera: None,
            motion: Default::default(),
            poses: Default::default(),
            mirror,
            frames: 0,
            ticks: 0.,
            rate: Default::default(),
            fps: 0.,
            display_rate: Default::default(),
            display_fps: 0.,
            progress,
            opening: Default::default(),
        })
    }
    // A smaller swap chain can leave a black border on a SwapChainPanel.
    // Fit only the internal scene. The panel and HUD stay native.
    fn request_size(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let [w, h] = self.panel_size;
        let render_scale = (width as f32 / w as f32).min(height as f32 / h as f32);
        self.renderer
            .set_presentation(whatever_engine::renderer::PresentationSettings {
                render_scale,
                ..self.renderer.presentation()
            });
    }
    fn set_cap(&mut self, cap: Option<f64>) -> Result<()> {
        self.clock.set_cap(cap, Instant::now())?;
        self.console.fps_cap = cap;
        Ok(())
    }
    fn overlay(&mut self) -> Result<Option<EguiOutput>> {
        if !self.console.is_open && !self.debug_overlay && self.world.screen_panels.is_empty() {
            return Ok(None);
        }
        let size = [
            self.renderer.ctx.config.width,
            self.renderer.ctx.config.height,
        ];
        let scale = size[1] as f32 / 720.;
        self.ui.set_pixels_per_point(scale);
        self.raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size[0] as f32 / scale, 720.),
        ));
        self.console.fps = self.fps;
        use whatever_engine::console::ConsoleAction;
        let mut action = ConsoleAction::None;
        let panels = whatever_engine::presentation::ScreenPanels::prepare(
            &self.ui,
            &self.world,
            self.vfs.as_ref(),
        );
        let output = self.ui.run(self.raw.take(), |ctx| {
            panels.draw(
                &ctx.layer_painter(egui::LayerId::background()),
                ctx.screen_rect(),
            );
            action = self.console.render(
                ctx,
                &self.registry,
                self.vfs.as_ref(),
                self.switches.clone(),
                &self.world,
            );
            if self.debug_overlay {
                whatever_engine::presentation::render_debug_overlay(
                    ctx,
                    self.fps,
                    self.ticks,
                    self.world.allocator.alive_entity_ids().count(),
                    self.console.fps_cap,
                    self.console.vsync,
                    self.sim.script_vm_label(),
                );
            }
        });
        match action {
            ConsoleAction::Quit => self.quit = true,
            ConsoleAction::SetFpsCap(cap) => self.set_cap(cap)?,
            ConsoleAction::SetVsync(enabled) => self.console.vsync = enabled,
            ConsoleAction::LoadScene { path, request_id } => self.sim.load_scene(path, request_id),
            ConsoleAction::SendIpc { mod_id, message } => self.sim.send(mod_id, *message),
            ConsoleAction::None => {}
        }
        Ok(Some(EguiOutput {
            paint_jobs: self.ui.tessellate(output.shapes, output.pixels_per_point),
            textures_delta: output.textures_delta,
            screen_descriptor: egui_wgpu::ScreenDescriptor {
                size_in_pixels: size,
                pixels_per_point: output.pixels_per_point,
            },
        }))
    }
    fn clear_keys(&mut self) {
        self.raw.events.clear();
        self.raw.modifiers = Default::default();
        if let Ok(mut input) = self.sim.shared.input.lock() {
            input.update_keys(vec![]);
        }
    }
    fn frame(&mut self, pad: &Reading) -> Result<bool> {
        if self.sim.is_finished() {
            self.sim.shutdown()?;
            anyhow::bail!("simulation stopped");
        }
        if let Ok(mut input) = self.sim.shared.input.lock() {
            input.controllers.update_console_pad(
                pad.connected != 0,
                if self.console.is_open { 0 } else { pad.buttons },
                if self.console.is_open {
                    [0.; 6]
                } else {
                    pad.axes
                },
            );
        }
        if let Ok(mut mirror) = self.mirror.lock() {
            for (level, msg) in mirror.drain(..) {
                self.console.push_log_line(&level, msg);
            }
        }
        if self.renderer.follow_up_pending() {
            if self.clock.ready(Instant::now()) {
                if let Some(frame) = self.renderer.ctx.acquire_frame()? {
                    self.renderer.present_follow_up(frame)?;
                    self.display_fps = self.display_rate.record(Instant::now());
                } else {
                    self.renderer.reset_presentation();
                }
                self.clock.clear_endpoint();
            }
            return Ok(true);
        }
        let sync_start = Instant::now();
        let mut sync = self.opening.loading();
        if !sync && let Some(update) = self.sim.take_presentation() {
            sync = true;
            for (owner, msg) in &update.events {
                self.console
                    .receive_event(owner, msg)
                    .map_err(anyhow::Error::msg)?;
            }
            for cmd in update.client_commands {
                use whatever_engine::script::ipc::ScriptMessage;
                match cmd {
                    ScriptMessage::EditText {
                        owner,
                        request_id,
                        text,
                        max_length,
                    } => {
                        if self.edit.is_some() {
                            self.sim.send(
                                owner,
                                whatever_engine::script::ipc::EngineMessage::TextResponse {
                                    request_id,
                                    text: None,
                                    error: Some("System editor already in use".into()),
                                },
                            );
                        } else {
                            self.clear_keys();
                            self.edit = Some(TextEdit {
                                owner,
                                request_id,
                                text,
                                max_length,
                            });
                        }
                    }
                    ScriptMessage::SetVsync { enabled } => self.console.vsync = enabled,
                    ScriptMessage::CloseWindow => self.quit = true,
                    ScriptMessage::SetWindowSize { width, height } => {
                        self.request_size(width, height)
                    }
                    ScriptMessage::SetPresentation {
                        upscaler,
                        render_scale,
                        sharpness,
                        frame_generation,
                    } => {
                        self.renderer.set_presentation(
                            whatever_engine::renderer::PresentationSettings {
                                upscaler,
                                render_scale,
                                sharpness,
                                frame_generation,
                            },
                        );
                    }
                    ScriptMessage::ResetPresentation => self.renderer.reset_presentation(),
                    ScriptMessage::SetFpsCap { fps } => self.set_cap(fps)?,
                    _ => {}
                }
            }
            if self.camera != update.main_camera {
                self.renderer.reset_presentation();
            }
            self.world = update.world;
            self.motion = update.motion;
            self.camera = update.main_camera;
            self.ticks = update.ticks_per_second;
            for cmd in update.render_cmds.into_values() {
                let index = cmd.key().1;
                self.poses.invalidate(index, &self.motion);
                // Active upserts are resolved together below. Updating them
                // here would synchronously load each mesh on the XAML thread.
                if matches!(
                    cmd,
                    whatever_engine::script::RenderCommand::UpsertMesh { .. }
                        | whatever_engine::script::RenderCommand::UpsertSprite { .. }
                        | whatever_engine::script::RenderCommand::UpsertText { .. }
                ) && self
                    .world
                    .allocator
                    .live_id(index)
                    .is_some_and(|id| self.world.is_active(&id))
                {
                    continue;
                }
                apply_render_command(&cmd, &mut self.renderer, &self.world, self.vfs.as_ref());
            }
        }
        if sync {
            let camera = self
                .camera
                .as_ref()
                .and_then(|id| self.world.camera_components.get(&id.index));
            if self.opening.poll(
                &self.world,
                camera,
                &mut self.renderer,
                &self.vfs,
                &self.progress,
            ) && self.opening.loading()
            {
                return Ok(false);
            }
        }
        let started = Instant::now();
        if self.frames > 0 && !self.clock.ready(started) {
            return Ok(true);
        }
        let Some(camera) = self.camera.as_ref() else {
            self.renderer.reset_presentation();
            return Ok(false);
        };
        if !self.world.is_active(camera) {
            self.renderer.reset_presentation();
            return Ok(false);
        }
        let Some(cam) = self.world.camera_components.get(&camera.index) else {
            return Ok(false);
        };
        // As on desktop, sample camera, lights, rigid props and bones at
        // the same display time. Keep UI queries on the simulation pose.
        let poses = self.motion.sample(&self.world, started);
        let authoritative = std::mem::replace(&mut self.world.transforms, poses);
        self.poses
            .sync(&mut self.renderer, &self.world, self.vfs.as_ref(), started);
        self.renderer.update_lighting(collect_lights(&self.world));
        let pose = self.world.world_transform(camera);
        self.world.transforms = authoritative;
        let Some(pose) = pose else { return Ok(false) };
        self.renderer.configure_camera(Some(cam));
        let vp = view_proj_from_entity(&pose, cam, self.renderer.aspect);
        let position = glam::Vec3::from(pose.position);
        let start = Instant::now();
        let Some(frame) = self.renderer.ctx.acquire_frame()? else {
            self.renderer.reset_presentation();
            return Ok(self.frames > 0);
        };
        let gui = self.overlay()?;
        self.renderer.render_acquired(
            frame,
            Some(vp),
            Some(position),
            gui.as_ref(),
            self.vfs.as_ref(),
            None,
        )?;
        if let Ok(mut sample) = self.sim.shared.frame_timings.lock() {
            let mut timings = self.renderer.timings.clone();
            timings.cpu_ms = start.elapsed().as_secs_f64() * 1000.;
            timings.fps_cap = self.console.fps_cap;
            timings.vsync =
                self.renderer.ctx.config.present_mode == egui_wgpu::wgpu::PresentMode::Fifo;
            *sample = Some(timings);
        }
        if TRACE_FRAMES {
            // Sparse logs avoid synchronous per-frame formatting on the player thread.
            let f = &self.renderer.timings;
            if f.frame_number.is_multiple_of(9) {
                tracing::info!(
                    "CPU_FRAME,{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{}",
                    f.frame_number,
                    f.frame_ms,
                    (start - sync_start).as_secs_f64() * 1000.,
                    f.acquire_ms,
                    f.lighting.prepare_ms,
                    f.encode_ms,
                    f.submit_ms,
                    f.present_ms,
                    f.draw_calls
                );
            }
            for sample in self.renderer.gpu_passes() {
                if let Some(ms) = sample.reflection_ms {
                    tracing::info!("GPU_REFLECTIONS,{},{:.4}", sample.frame, ms);
                }
                if sample.frame.is_multiple_of(9) {
                    tracing::info!(
                        "GPU_FRAME,{},{:.4},{:.4},{:.4}",
                        sample.frame,
                        sample.scene_ms,
                        sample.camera_ms,
                        sample.reconstruction_ms
                    );
                }
            }
        }
        self.clock.complete(started);
        if self.renderer.follow_up_pending() {
            self.clock
                .insert_endpoint(started, self.renderer.timings.frame_ms, self.console.vsync);
        }
        self.renderer.ctx.set_vsync(self.console.vsync);
        self.frames += 1;
        if matches!(self.frames, 1 | 120 | 1800) {
            let (hits, misses, compute_misses) = egui_wgpu::wgpu::hal::dx12::xbox_cache::counts();
            tracing::info!(hits, misses, compute_misses, "Xbox shader bytecode");
        }
        self.fps = self.rate.record(Instant::now());
        self.display_fps = self.display_rate.record(Instant::now());
        Ok(true)
    }
}
#[repr(C)]
struct Reading {
    connected: u32,
    buttons: u32,
    axes: [f32; 6],
}
unsafe fn report(out: *mut u8, len: usize, text: &str) {
    if out.is_null() || len == 0 {
        return;
    }
    let n = text.len().min(len - 1);
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), out, n);
        *out.add(n) = 0;
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_open(
    panel: *mut c_void,
    root: *const c_char,
    local: *const c_char,
    width: u32,
    height: u32,
    secret: *const c_char,
    unlock: *mut i32,
    out: *mut u8,
    len: usize,
) -> *mut c_void {
    let result = (|| {
        ensure!(!root.is_null() && !local.is_null(), "missing package paths");
        ensure!(!unlock.is_null(), "missing startup result");
        unsafe {
            *unlock = 0;
        }
        let password = if secret.is_null() {
            None
        } else {
            Some(whatever_engine::packing::PackPassword::new(
                unsafe { CStr::from_ptr(secret) }.to_str()?.to_owned(),
            )?)
        };
        unsafe {
            Player::open(
                panel,
                Path::new(CStr::from_ptr(root).to_str()?),
                Path::new(CStr::from_ptr(local).to_str()?),
                width,
                height,
                password.as_ref(),
            )
        }
    })();
    match result {
        Ok(p) => Box::into_raw(Box::new(p)).cast(),
        Err(e) => {
            if !unlock.is_null()
                && (e.is::<whatever_engine::packing::PasswordRequired>()
                    || e.is::<whatever_engine::packing::UnlockFailed>())
            {
                unsafe { *unlock = if secret.is_null() { 1 } else { 2 } };
            }
            unsafe { report(out, len, &format!("{e:#}")) };
            ptr::null_mut()
        }
    }
}
// The XAML thread copies the UTF-8 draft before its next call into the player.
// No clipboard or text from a different mod goes through the input snapshot.
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_edit_request(
    handle: *mut c_void,
    data: *mut *const u8,
    len: *mut usize,
) -> u32 {
    let Some(p) = (unsafe { handle.cast::<Player>().as_ref() }) else {
        return 0;
    };
    let Some(edit) = &p.edit else { return 0 };
    if data.is_null() || len.is_null() {
        return 0;
    }
    unsafe {
        *data = edit.text.as_ptr();
        *len = edit.text.len();
    }
    edit.max_length
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_edit_finish(
    handle: *mut c_void,
    status: i32,
    data: *const u8,
    len: usize,
) {
    let Some(p) = (unsafe { handle.cast::<Player>().as_mut() }) else {
        return;
    };
    let Some(edit) = p.edit.take() else { return };
    let text = if status == 1 && !data.is_null() && len <= 4 * edit.max_length as usize {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) })
            .ok()
            .map(|s| s.replace("\r\n", "\n").replace('\r', "\n"))
            .filter(|s| s.encode_utf16().count() <= edit.max_length as usize)
    } else {
        None
    };
    let error = (status != 0 && text.is_none()).then(|| "System text entry failed".to_owned());
    p.sim.send(
        edit.owner,
        whatever_engine::script::ipc::EngineMessage::TextResponse {
            request_id: edit.request_id,
            text,
            error,
        },
    );
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_frame(
    handle: *mut c_void,
    pad: *const Reading,
    out: *mut u8,
    len: usize,
) -> i32 {
    let (Some(p), Some(r)) = (unsafe { handle.cast::<Player>().as_mut() }, unsafe {
        pad.as_ref()
    }) else {
        return -1;
    };
    let before = p.renderer.timings.presented_frames;
    match p.frame(r) {
        Ok(false) => {
            let view = p.progress.snapshot();
            let mut label = view.label;
            if !view.detail.is_empty() {
                label.push_str("   ·   ");
                label.push_str(&view.detail);
            }
            if let Some((i, n)) = view.item {
                label.push_str(&format!("   {i} / {n}"));
            }
            unsafe { report(out, len, &label) };
            0
        }
        Ok(true) => {
            if p.quit {
                return 2;
            }
            if p.renderer.timings.presented_frames == before {
                // Host.cpp uses 3 for a generic retry. A larger value encodes
                // the remaining cap delay in microseconds, plus that base.
                // Recheck long waits so input and cap changes stay responsive.
                const RETRY: i32 = 3;
                let now = Instant::now();
                return match p.clock.deadline() {
                    Some(deadline) if deadline > now => {
                        RETRY + (deadline - now).as_micros().clamp(1, 50_000) as i32
                    }
                    _ => RETRY,
                };
            }
            if p.frames == 1 || p.renderer.timings.presented_frames.is_multiple_of(90) {
                unsafe {
                    report(
                        out,
                        len,
                        &format!(
                            "{} | {}x{} | scene {}x{} | {} entities | {:.1} ticks/s | {:.1} FPS rendered | {:.1} FPS presented | {} generated | frame {}",
                            p.renderer.ctx.adapter_name,
                            p.renderer.ctx.config.width,
                            p.renderer.ctx.config.height,
                            p.renderer.timings.render_width,
                            p.renderer.timings.render_height,
                            p.world.allocator.alive_entity_ids().count(),
                            p.ticks,
                            p.fps,
                            p.display_fps,
                            p.renderer.timings.generated_frames,
                            p.frames
                        ),
                    )
                };
            }
            1
        }
        Err(e) => {
            unsafe { report(out, len, &format!("{e:#}")) };
            -1
        }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_suspend(handle: *mut c_void, suspend: i32) {
    if let Some(p) = unsafe { handle.cast::<Player>().as_mut() } {
        if suspend != 0 {
            p.clear_keys();
            p.renderer.reset_presentation();
            p.clock.clear_endpoint();
        }
        if suspend != 0
            && let Ok(mut input) = p.sim.shared.input.lock()
        {
            input.controllers = Default::default();
        }
        p.sim.set_suspended(suspend != 0);
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_close(handle: *mut c_void) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle.cast::<Player>()) });
    }
}

// Event-driven delivery preserves a short press/release pair between simulation ticks.
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_key(
    handle: *mut c_void,
    scan: u32,
    vk: u32,
    down: i32,
    repeat: i32,
    mods: u32,
) -> i32 {
    use winit::{keyboard::PhysicalKey, platform::scancode::PhysicalKeyExtScancode};
    let Some(p) = (unsafe { handle.cast::<Player>().as_mut() }) else {
        return 0;
    };
    let down = down != 0;
    if vk == 0 {
        p.clear_keys();
        return 0;
    }
    if vk == 0x70 || vk == 0x71 {
        if down && repeat == 0 {
            if vk == 0x70 {
                p.debug_overlay = !p.debug_overlay;
                tracing::info!(open = p.debug_overlay, "Xbox debug overlay");
            } else {
                p.console.toggle();
                p.clear_keys();
                tracing::info!(open = p.console.is_open, "Xbox developer console");
            }
        }
        return 1;
    }
    if p.console.is_open && vk == 27 {
        if down && repeat == 0 {
            p.console.escape();
        }
        return 1;
    }
    let code = match PhysicalKey::from_scancode(scan) {
        PhysicalKey::Code(k) if scan != 0 => format!("{k:?}"),
        _ => match vk {
            65..=90 => format!("Key{}", char::from_u32(vk).unwrap_or_default()),
            48..=57 => format!("Digit{}", vk - 48),
            112..=135 => format!("F{}", vk - 111),
            8 => "Backspace".into(),
            9 => "Tab".into(),
            13 => "Enter".into(),
            16 => "ShiftLeft".into(),
            17 => "ControlLeft".into(),
            18 => "AltLeft".into(),
            27 => "Escape".into(),
            32 => "Space".into(),
            37 => "ArrowLeft".into(),
            38 => "ArrowUp".into(),
            39 => "ArrowRight".into(),
            40 => "ArrowDown".into(),
            _ => return 0,
        },
    };
    if p.console.is_open {
        let modifiers = egui::Modifiers {
            ctrl: mods & 1 != 0,
            command: mods & 1 != 0,
            shift: mods & 2 != 0,
            alt: mods & 4 != 0,
            ..Default::default()
        };
        p.raw.modifiers = modifiers;
        if let Some(key) = egui::Key::from_name(
            code.strip_prefix("Key")
                .or_else(|| code.strip_prefix("Digit"))
                .unwrap_or(&code),
        ) {
            p.raw.events.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: down,
                repeat: repeat != 0,
                modifiers,
            });
        }
        // CharacterReceived supplies layout-aware text separately.
        return 0;
    }
    if let Ok(mut input) = p.sim.shared.input.lock() {
        let mut keys = input.keys.clone();
        if down && !keys.contains(&code) {
            keys.push(code);
        } else if !down {
            keys.retain(|k| k != &code);
        }
        input.update_keys(keys);
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_character(handle: *mut c_void, value: u32) {
    if let Some(p) = unsafe { handle.cast::<Player>().as_mut() }
        && p.console.is_open
        && let Some(ch) = char::from_u32(value)
        && !ch.is_control()
    {
        p.raw.events.push(egui::Event::Text(ch.to_string()));
    }
}
