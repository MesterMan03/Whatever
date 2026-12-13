#![cfg(target_vendor = "uwp")]
//! Console host boundary. The package supplies paths, a DX12 panel and a controller
//! reading. Game code, asset resolution and authoritative simulation stay in the engine.
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    ffi::{CStr, c_char, c_void},
    path::Path,
    ptr,
    sync::{Arc, OnceLock},
    time::Instant,
};
use whatever_engine::{
    ecs::{EntityId, Transform, World},
    logging::LogMirror,
    renderer::*,
    runtime::*,
    vfs::VfsHandle,
};
use whatever_platform::{
    NativePlatform, Platform,
    xbox::{SwapChainPanel, set_roots},
};

struct Player {
    registry: Arc<whatever_engine::mods::ModRegistry>,
    switches: whatever_engine::debug::SharedDebugSwitches,
    console: whatever_engine::console::DevConsole,
    ui: egui::Context,
    raw: egui::RawInput,
    debug_overlay: bool,
    clock: whatever_engine::presentation::FrameClock,
    quit: bool,
    renderer: Renderer,
    sim: SimulationHandle,
    vfs: VfsHandle,
    world: World,
    camera: Option<EntityId>,
    poses: HashMap<u32, (EntityId, Transform)>,
    mirror: LogMirror,
    frames: u64,
    ticks: f32,
    rate: whatever_engine::presentation::RateMeter,
    fps: f32,
    progress: StartupProgress,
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
        let registry = game.registry.clone();
        let switches = game.debug.shared_switches();
        let vfs = Arc::clone(&game.vfs);
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let context = rt
            .block_on(WgpuContext::new(NativePlatform::create_surface(unsafe {
                SwapChainPanel::new(panel, width, height)
            })?))
            .context("initialize Xbox swap chain")?;
        let renderer = rt
            .block_on(Renderer::new(context))
            .context("initialize scene renderer")?;
        let sim = SimulationHandle::spawn_with_progress(game, progress.clone())?;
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
            sim,
            vfs,
            world: World::new(),
            camera: None,
            poses: Default::default(),
            mirror,
            frames: 0,
            ticks: 0.,
            rate: Default::default(),
            fps: 0.,
            progress,
        })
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
        let output = self.ui.run(self.raw.take(), |ctx| {
            whatever_engine::presentation::draw_screen_panels(
                &ctx.layer_painter(egui::LayerId::background()),
                ctx.screen_rect(),
                &self.world,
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
            ConsoleAction::SendIpc { mod_id, message } => self.sim.send(mod_id, message),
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
        if let Some(update) = self.sim.take_presentation() {
            for (owner, msg) in &update.events {
                self.console
                    .receive_event(owner, msg)
                    .map_err(anyhow::Error::msg)?;
            }
            for cmd in update.client_commands {
                use whatever_engine::script::ipc::ScriptMessage;
                match cmd {
                    ScriptMessage::SetVsync { enabled } => self.console.vsync = enabled,
                    ScriptMessage::SetFpsCap { fps } => self.set_cap(fps)?,
                    _ => {}
                }
            }
            self.world = update.world;
            self.camera = update.main_camera;
            self.ticks = update.ticks_per_second;
            for cmd in update.render_cmds.into_values() {
                self.poses.remove(&cmd.key().1);
                apply_render_command(&cmd, &mut self.renderer, &self.world, self.vfs.as_ref());
            }
            sync_render_transforms(
                &mut self.renderer,
                &self.world,
                self.vfs.as_ref(),
                &mut self.poses,
            );
            self.renderer.update_lighting(collect_lights(&self.world));
        }
        let started = Instant::now();
        if self.frames > 0 && !self.clock.ready(started) {
            return Ok(true);
        }
        let Some(camera) = self.camera.as_ref() else {
            return Ok(false);
        };
        let Some((pose, cam)) = self
            .world
            .world_transform(camera)
            .zip(self.world.camera_components.get(&camera.index))
        else {
            return Ok(false);
        };
        self.renderer.configure_camera(Some(cam));
        let vp = view_proj_from_entity(&pose, cam, self.renderer.aspect);
        let position = glam::Vec3::from(pose.position);
        let start = Instant::now();
        let Some(frame) = self.renderer.ctx.acquire_frame()? else {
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
        self.clock.complete(started);
        self.renderer.ctx.set_vsync(self.console.vsync);
        self.frames += 1;
        self.fps = self.rate.record(Instant::now());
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
    let before = p.frames;
    match p.frame(r) {
        Ok(false) => {
            unsafe { report(out, len, &p.progress.label()) };
            0
        }
        Ok(true) => {
            if p.quit {
                return 2;
            }
            if p.frames == before {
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
            if p.frames == 1 || p.frames.is_multiple_of(90) {
                unsafe {
                    report(
                        out,
                        len,
                        &format!(
                            "{} | {}x{} | {} entities | {:.1} ticks/s | {:.1} FPS | frame {}",
                            p.renderer.ctx.adapter_name,
                            p.renderer.ctx.config.width,
                            p.renderer.ctx.config.height,
                            p.world.allocator.alive_entity_ids().count(),
                            p.ticks,
                            p.fps,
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
