//! Browser entry point. The page owns browser events and audio permissions.
//! The simulation, physics, render graph and game panels are the native ones.
#![cfg(target_arch = "wasm32")]

mod input;
mod log;
use anyhow::Result;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;
use web_time::Instant;
use whatever_engine::{
    console::{ConsoleAction, DevConsole},
    ecs::{CameraComponent, VolumetricQuality},
    presentation::{RateMeter, ScreenPanels, render_debug_overlay},
    renderer::{
        EguiOutput, PresentationSettings, RenderPoses, Renderer, WgpuContext, collect_lights,
        view_proj_from_entity,
    },
    runtime::WebSimulation,
    script::ipc::{InputMode, ScriptMessage},
    vfs::VfsHandle,
};
use whatever_platform::{NativePlatform, Platform};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = WhateverWeb)]
    async fn loading(label: &str, detail: &str, index: usize, count: usize);
}

#[wasm_bindgen]
pub struct Player {
    simulation: WebSimulation,
    renderer: Renderer,
    poses: RenderPoses,
    ui: egui::Context,
    vfs: VfsHandle,
    camera: Option<whatever_engine::ecs::EntityId>,
    mode: InputMode,
    console: DevConsole,
    overlay: bool,
    fps: RateMeter,
    closed: bool,
    title: String,
    presented_tick: Option<u64>,
    frame_interval: f64,
    next_frame: f64,
    profile_view: Option<ProfileView>,
}

// Only an opt-in diagnostic page sets these. Keep the mod's camera and
// persisted settings unchanged when comparing render passes on a device.
struct ProfileView {
    single_sample: bool,
    skip_volumetrics: bool,
    skip_post: bool,
    skip_scene: bool,
}

impl ProfileView {
    fn camera(&self, source: &CameraComponent) -> CameraComponent {
        let mut camera = source.clone();
        if self.single_sample {
            camera.msaa = 1;
        }
        if self.skip_volumetrics {
            camera.volumetrics = VolumetricQuality::Off;
        }
        if self.skip_post {
            camera.post_shader = None;
        }
        camera
    }
}

fn error(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}

#[wasm_bindgen(js_name = openPlayer)]
pub async fn open_player(canvas: HtmlCanvasElement, bytes: Vec<u8>) -> Result<Player, JsError> {
    log::init();
    let surface = NativePlatform::create_surface(canvas).map_err(error)?;
    let gpu = WgpuContext::with_timestamps(surface, false)
        .await
        .map_err(error)?;
    let renderer = Renderer::new(gpu).await.map_err(error)?;
    let simulation = WebSimulation::open(bytes, loading).await.map_err(error)?;
    let vfs = simulation.vfs();
    let title = simulation.name().to_owned();
    Ok(Player {
        simulation,
        renderer,
        poses: Default::default(),
        ui: Default::default(),
        vfs,
        camera: None,
        mode: InputMode::Default,
        console: DevConsole::new(),
        overlay: false,
        fps: RateMeter::default(),
        closed: false,
        presented_tick: None,
        frame_interval: 0.,
        next_frame: 0.,
        profile_view: None,
        title,
    })
}

#[wasm_bindgen]
impl Player {
    #[wasm_bindgen(getter)]
    pub fn title(&self) -> String {
        self.title.clone()
    }

    pub fn start(&mut self) -> Result<(), JsError> {
        self.simulation.start().map_err(error)
    }

    #[wasm_bindgen(js_name = withScript)]
    pub fn with_script(
        &mut self,
        id: &str,
        run: &web_sys::js_sys::Function,
    ) -> Result<JsValue, JsValue> {
        self.simulation
            .with_script(id, || run.call0(&JsValue::UNDEFINED))
            .map_err(error)?
    }

    pub fn focus(&mut self, focused: bool, suspended: bool) -> Result<(), JsError> {
        self.simulation.focus(focused, suspended).map_err(error)
    }

    pub fn frame(
        &mut self,
        width: u32,
        height: u32,
        seconds: f64,
        state: &str,
    ) -> Result<u32, JsError> {
        self.draw(width.max(1), height.max(1), seconds, state)
            .map_err(error)
    }

    #[wasm_bindgen(js_name = profileView)]
    pub fn profile_view(
        &mut self,
        single_sample: bool,
        skip_volumetrics: bool,
        skip_post: bool,
        skip_scene: bool,
    ) {
        self.profile_view = (single_sample || skip_volumetrics || skip_post || skip_scene)
            .then_some(ProfileView {
                single_sample,
                skip_volumetrics,
                skip_post,
                skip_scene,
            });
    }

    /// The frame counter advances only when draw actually submits a scene.
    /// Keep diagnostic serialization off the normal presentation path.
    #[wasm_bindgen(js_name = profileSample)]
    pub fn profile_sample(&self) -> String {
        let tick = self.simulation.latest_tick();
        let frame = &self.renderer.timings;
        serde_json::json!({
            "frame": frame.frame_number,
            "fpsCap": self.console.fps_cap,
            "tick": tick.tick_number,
            "tickMs": tick.total_ms,
            "scriptsMs": tick.scripts_ms,
            "physicsMs": tick.physics_ms,
            "renderCpuMs": frame.cpu_ms,
            "encodeMs": frame.encode_ms,
            "submitMs": frame.submit_ms,
            "gpuMs": frame.gpu_ms,
            "draws": frame.draw_calls,
            "shadowDraws": frame.lighting.shadow_draws,
            "visibleLights": frame.lighting.visible,
            "reflectionPasses": frame.reflections.passes,
            "entities": tick.entities,
            "width": frame.width,
            "height": frame.height,
            "renderWidth": frame.render_width,
            "renderHeight": frame.render_height,
        })
        .to_string()
    }

    pub fn shutdown(&mut self) -> Result<(), JsError> {
        self.closed = true;
        self.simulation.shutdown().map_err(error)
    }
}

impl Player {
    fn draw(&mut self, width: u32, height: u32, seconds: f64, state: &str) -> Result<u32> {
        let mut input: input::Frame = serde_json::from_str(state)?;
        let was_open = self.console.is_open;
        let was_overlay = self.overlay;
        let events = input.engine_input(&mut self.console, &mut self.overlay, height);
        let repaint = was_overlay != self.overlay || was_open || self.console.is_open;
        self.simulation
            .input(|dst| input.apply(dst, self.mode, was_open || self.console.is_open))?;
        let config = &self.renderer.ctx.config;
        let resized = (width, height) != (config.width, config.height);
        if resized {
            self.renderer.resize(width, height);
        }
        for msg in self.simulation.advance(&mut self.console)? {
            self.receive(msg);
        }
        if self.closed || self.simulation.stopped() {
            return Ok(0);
        }
        {
            let frame = self.simulation.scene();
            if !resized
                && !repaint
                && (Some(frame.tick) == self.presented_tick || seconds + 0.0005 < self.next_frame)
            {
                return Ok(self.input_mode());
            }
            self.presented_tick = Some(frame.tick);
            self.next_frame = (self.next_frame + self.frame_interval).max(seconds);
            if self.next_frame <= seconds {
                self.next_frame = seconds + self.frame_interval;
            }
            let world = frame.world;
            if self.camera != frame.main_camera {
                self.renderer.reset_presentation();
                self.camera = frame.main_camera;
            }
            let commands: std::collections::HashMap<_, _> = frame
                .render_cmds
                .drain(..)
                .map(|cmd| (cmd.key(), cmd))
                .collect();
            self.poses.apply_updates(
                commands.into_values(),
                None,
                &mut self.renderer,
                world,
                self.vfs.as_ref(),
            );
            let vfs = self.vfs.as_ref();
            let panels = ScreenPanels::prepare(&self.ui, world, vfs);
            self.console.fps = self.fps.record(Instant::now());
            self.console.vsync = true;
            let mut action = ConsoleAction::None;
            let output = self.ui.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width as f32, height as f32),
                    )),
                    time: Some(seconds),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    panels.draw(
                        &ctx.layer_painter(egui::LayerId::background()),
                        ctx.screen_rect(),
                    );
                    if self.console.is_open {
                        action = self.console.render(
                            ctx,
                            frame.registry,
                            vfs,
                            frame.debug.shared_switches(),
                            world,
                        );
                    }
                    if self.overlay && !self.console.is_open {
                        render_debug_overlay(
                            ctx,
                            self.console.fps,
                            frame.tps,
                            world.allocator.alive_entity_ids().count(),
                            self.console.fps_cap,
                            true,
                            "Browser JavaScript",
                        );
                    }
                },
            );
            let ui = EguiOutput {
                paint_jobs: self.ui.tessellate(output.shapes, output.pixels_per_point),
                textures_delta: output.textures_delta,
                screen_descriptor: egui_wgpu::ScreenDescriptor {
                    size_in_pixels: [width, height],
                    pixels_per_point: output.pixels_per_point,
                },
            };
            let now = Instant::now();
            let camera = frame
                .main_camera
                .filter(|_| {
                    !self
                        .profile_view
                        .as_ref()
                        .is_some_and(|view| view.skip_scene)
                })
                .as_ref()
                .filter(|id| world.is_active(id))
                .and_then(|id| {
                    Some((
                        world.world_transform(id)?,
                        world.camera_components.get(&id.index)?,
                    ))
                });
            let vp = camera
                .as_ref()
                .map(|(pose, cam)| view_proj_from_entity(pose, cam, self.renderer.aspect));
            let pos = camera.as_ref().map(|(pose, _)| pose.position.into());
            self.poses.sync(&mut self.renderer, world, vfs, now);
            let source = camera.map(|(_, cam)| cam);
            let override_camera = self
                .profile_view
                .as_ref()
                .zip(source)
                .map(|(view, cam)| view.camera(cam));
            self.renderer
                .configure_camera(override_camera.as_ref().or(source));
            self.renderer.update_lighting(collect_lights(world));
            self.renderer.render(vp, pos, Some(&ui), vfs)?;
            self.renderer.timings.vsync = true;
            self.renderer.timings.fps_cap = self.console.fps_cap;
            self.simulation.record_frame(&self.renderer.timings);
            match action {
                ConsoleAction::Quit => return Ok(0),
                ConsoleAction::SetFpsCap(fps) => self.receive(ScriptMessage::SetFpsCap { fps }),
                ConsoleAction::SetVsync(false) => self
                    .console
                    .push_log_line("WARN", "The browser controls VSync.".into()),
                action => self.simulation.command(action),
            }
        }
        Ok(self.input_mode())
    }

    fn input_mode(&self) -> u32 {
        if self.console.is_open {
            return 5;
        }
        match self.mode {
            InputMode::Default => 1,
            InputMode::Game => 2,
            InputMode::Pointer => 3,
            InputMode::Text => 4,
        }
    }

    fn receive(&mut self, msg: ScriptMessage) {
        match msg {
            ScriptMessage::SetFpsCap { fps } => {
                self.console.fps_cap = fps;
                self.frame_interval = fps.map_or(0., |rate| 1. / rate.max(1.));
                self.next_frame = 0.;
            }
            ScriptMessage::CloseWindow => self.closed = true,
            ScriptMessage::SetInputMode { mode } => self.mode = mode,
            ScriptMessage::SetWindowTitle { title } => self.title = title,
            ScriptMessage::SetPresentation {
                upscaler,
                render_scale,
                sharpness,
                ..
            } => self.renderer.set_presentation(PresentationSettings {
                upscaler,
                render_scale,
                sharpness,
                frame_generation: false,
            }),
            ScriptMessage::ResetPresentation => self.renderer.reset_presentation(),
            ScriptMessage::Rumble {
                low,
                high,
                duration_ms,
                ..
            } => input::rumble(low, high, duration_ms),
            _ => {}
        }
    }
}
