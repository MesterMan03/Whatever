use super::input::Contacts;
use anyhow::Result;
use std::time::Instant;
use whatever_engine::{
    ecs::{EntityId, Transform, World},
    presentation::{FrameClock, MotionHistory, ScreenPanels},
    renderer::{
        EguiOutput, OpeningScene, PresentationSettings, RenderPoses, Renderer, collect_lights,
        view_proj_from_entity,
    },
    runtime::{SimulationHandle, StartupProgress},
    script::ipc::ScriptMessage,
    vfs::VfsHandle,
};

pub struct Scene {
    vfs: VfsHandle,
    progress: StartupProgress,
    world: World,
    camera: Option<EntityId>,
    motion: MotionHistory,
    undo: Vec<(u32, Transform)>,
    poses: RenderPoses,
    opening: OpeningScene,
    ui: egui::Context,
    settings: PresentationSettings,
    pub clock: FrameClock,
    first: bool,
}

impl Scene {
    pub fn new(vfs: VfsHandle, progress: StartupProgress) -> Self {
        Self {
            vfs,
            progress,
            world: World::new(),
            camera: None,
            first: true,
            motion: Default::default(),
            undo: Vec::new(),
            poses: Default::default(),
            opening: Default::default(),
            settings: Default::default(),
            clock: Default::default(),
            ui: Default::default(),
        }
    }

    pub fn restore(&mut self, renderer: &mut Renderer) {
        // A restored Android surface must also redraw the splash during GPU uploads.
        self.first = true;
        self.ui = Default::default();
        self.poses = Default::default();
        self.opening = Default::default();
        renderer.set_presentation(self.settings);
    }

    fn loading(&self, renderer: &mut Renderer) -> Result<bool> {
        if self.first {
            let size = [renderer.ctx.config.width, renderer.ctx.config.height];
            let scale = size[1] as f32 / 720.;
            self.ui.set_pixels_per_point(scale);
            let area = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0] as f32 / scale, 720.),
            );
            let status = self.progress.snapshot();
            let output = self.ui.run(
                egui::RawInput {
                    screen_rect: Some(area),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::NONE
                                .fill(egui::Color32::BLACK)
                                .inner_margin(44),
                        )
                        .show(ctx, |ui| {
                            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        egui::RichText::new(&status.label)
                                            .size(20.)
                                            .color(egui::Color32::WHITE),
                                    );
                                    if let Some((i, n)) = status.item {
                                        ui.label(format!("{i} / {n}"));
                                    }
                                });
                            });
                        });
                },
            );
            let overlay = EguiOutput {
                paint_jobs: self.ui.tessellate(output.shapes, output.pixels_per_point),
                textures_delta: output.textures_delta,
                screen_descriptor: egui_wgpu::ScreenDescriptor {
                    size_in_pixels: size,
                    pixels_per_point: output.pixels_per_point,
                },
            };
            renderer.render(None, None, Some(&overlay), self.vfs.as_ref())?;
        }
        Ok(true)
    }

    pub fn draw(
        &mut self,
        sim: &mut SimulationHandle,
        renderer: &mut Renderer,
        input: &mut Contacts,
    ) -> Result<bool> {
        if sim.is_finished() {
            sim.shutdown()?;
            return Ok(false);
        }
        let now = Instant::now();
        if !self.clock.ready(now) {
            return Ok(true);
        }
        if !self.opening.loading()
            && let Some(update) = sim.take_presentation()
        {
            for cmd in update.client_commands {
                match cmd {
                    // iOS owns the app lifetime. Stopping the display link here
                    // would leave an unresponsive last frame on the screen.
                    #[cfg(target_os = "android")]
                    ScriptMessage::CloseWindow => return Ok(false),
                    ScriptMessage::SetInputMode { mode } if mode != input.mode => {
                        input.cancel(sim);
                        input.mode = mode;
                    }
                    ScriptMessage::SetFpsCap { fps } => self.clock.set_cap(fps, now)?,
                    ScriptMessage::ResetPresentation => renderer.reset_presentation(),
                    ScriptMessage::SetPresentation {
                        upscaler,
                        render_scale,
                        sharpness,
                        ..
                    } => {
                        self.settings = PresentationSettings {
                            upscaler,
                            render_scale,
                            sharpness,
                            frame_generation: false,
                        };
                        renderer.set_presentation(self.settings);
                    }
                    _ => {}
                }
            }
            if self.camera != update.main_camera {
                renderer.reset_presentation();
            }
            self.world = update.world;
            self.motion = update.motion;
            self.camera = update.main_camera;
            self.poses.apply_updates(
                update.render_cmds.into_values(),
                Some(&self.motion),
                renderer,
                &self.world,
                self.vfs.as_ref(),
            );
        }
        let Some(camera) = self.camera.as_ref().filter(|id| self.world.is_active(id)) else {
            return self.loading(renderer);
        };
        let Some(cam) = self.world.camera_components.get(&camera.index) else {
            return self.loading(renderer);
        };
        if self
            .opening
            .poll(&self.world, Some(cam), renderer, &self.vfs, &self.progress)
        {
            return self.loading(renderer);
        }
        let pose = self
            .motion
            .with_sample(&mut self.world, now, &mut self.undo, |world| {
                self.poses.sync(renderer, world, self.vfs.as_ref(), now);
                renderer.update_lighting(collect_lights(world));
                world.world_transform(camera)
            });
        let Some(pose) = pose else { return Ok(true) };
        let cam = &self.world.camera_components[&camera.index];
        renderer.configure_camera(Some(cam));
        let vp = view_proj_from_entity(&pose, cam, renderer.aspect);
        let Some(frame) = renderer.ctx.acquire_frame()? else {
            renderer.reset_presentation();
            return Ok(true);
        };
        let overlay = if self.world.screen_panels.is_empty() {
            None
        } else {
            let size = [renderer.ctx.config.width, renderer.ctx.config.height];
            let scale = size[1] as f32 / 720.;
            self.ui.set_pixels_per_point(scale);
            let area = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0] as f32 / scale, 720.),
            );
            let panels = ScreenPanels::prepare(&self.ui, &self.world, self.vfs.as_ref());
            let output = self.ui.run(
                egui::RawInput {
                    screen_rect: Some(area),
                    ..Default::default()
                },
                |ctx| {
                    panels.draw(&ctx.layer_painter(egui::LayerId::background()), area);
                },
            );
            Some(EguiOutput {
                paint_jobs: self.ui.tessellate(output.shapes, output.pixels_per_point),
                textures_delta: output.textures_delta,
                screen_descriptor: egui_wgpu::ScreenDescriptor {
                    size_in_pixels: size,
                    pixels_per_point: output.pixels_per_point,
                },
            })
        };
        renderer.render_acquired(
            frame,
            Some(vp),
            Some(glam::Vec3::from(pose.position)),
            overlay.as_ref(),
            self.vfs.as_ref(),
            None,
        )?;
        if let Ok(mut sample) = sim.shared.frame_timings.lock() {
            *sample = Some(renderer.timings.clone());
        }
        if self.first {
            tracing::info!("Presented first mobile frame");
            self.first = false;
        }
        self.clock.complete(now);
        Ok(true)
    }
}
