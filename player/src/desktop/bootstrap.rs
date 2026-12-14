use super::*;
use anyhow::Context;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use whatever_engine::runtime::{StartupProgress, StartupView};
use whatever_platform::{NativePlatform, Platform};

pub(super) struct ClientSurface {
    pub window: Arc<Window>,
    pub renderer: Renderer,
    pub ctx: egui::Context,
    pub state: egui_winit::State,
}
impl ClientSurface {
    pub fn new(event_loop: &ActiveEventLoop, name: &str) -> anyhow::Result<Self> {
        let icon = whatever_engine::runtime::installation_root()
            .ok()
            .and_then(|root| image::open(root.join("branding/icon.png")).ok())
            .and_then(|image| {
                let image = image.to_rgba8();
                let (width, height) = image.dimensions();
                winit::window::Icon::from_rgba(image.into_raw(), width, height).ok()
            });
        let attrs = Window::default_attributes()
            .with_title(name)
            .with_window_icon(icon)
            .with_visible(false);
        #[cfg(windows)]
        let attrs = embedded_window_attributes(attrs)?;
        if std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_some() {
            event_loop.listen_device_events(winit::event_loop::DeviceEvents::Always);
        }
        let background = std::env::var_os("WHATEVER_BACKGROUND_TEST").is_some();
        #[cfg(windows)]
        let attrs = if background {
            use winit::platform::windows::WindowAttributesExtWindows;
            // Windows stops delivering regular WM_PAINT to hidden surfaces.
            // Keep the swapchain live outside the desktop without activating it.
            attrs
                .with_active(false)
                .with_skip_taskbar(true)
                .with_position(winit::dpi::PhysicalPosition::new(-20000, -20000))
        } else {
            attrs
        };
        let window = Arc::new(event_loop.create_window(attrs)?);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let graphics = rt.block_on(WgpuContext::new(NativePlatform::create_surface(
            window.clone(),
        )?))?;
        let renderer = rt.block_on(Renderer::new(graphics))?;
        let ctx = egui::Context::default();
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            None,
            None,
            None,
        );
        // A desktop integration test still needs the native swapchain, but
        // must never claim keyboard focus from the user's foreground window.
        if !background || cfg!(windows) {
            window.set_visible(true);
        }
        if !background && std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_none() {
            window.focus_window();
        }
        Ok(Self {
            window,
            renderer,
            ctx,
            state,
        })
    }
    fn draw(&mut self, status: &StartupView, failed: bool) -> anyhow::Result<()> {
        let input = self.state.take_egui_input(&self.window);
        let output = self.ctx.run(input, |ctx| splash(ctx, status, failed));
        self.state
            .handle_platform_output(&self.window, output.platform_output);
        let ppp = output.pixels_per_point;
        let output = EguiOutput {
            paint_jobs: self.ctx.tessellate(output.shapes, ppp),
            textures_delta: output.textures_delta,
            screen_descriptor: egui_wgpu::ScreenDescriptor {
                size_in_pixels: [
                    self.renderer.ctx.config.width,
                    self.renderer.ctx.config.height,
                ],
                pixels_per_point: ppp,
            },
        };
        self.renderer.render(
            None,
            None,
            Some(&output),
            &whatever_engine::vfs::LayeredVfs::new(),
        )
    }
}

/// This screen uses only the built-in font so it can draw before packs unlock.
pub(super) fn splash(ctx: &egui::Context, status: &StartupView, failed: bool) {
    use egui::{Align, Color32, Frame, Layout, RichText};

    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(Color32::BLACK).inner_margin(32))
        .show(ctx, |ui| {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.set_max_width(ui.available_width().min(720.0));
                if failed {
                    ui.label(RichText::new("Close this window to exit.").color(Color32::GRAY));
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Startup failed: {}", status.label))
                                .size(18.0)
                                .color(Color32::WHITE),
                        );
                    });
                } else {
                    // Counts are per operation. When work has no defensible
                    // denominator keep the spinner and show elapsed time.
                    // A nested top-down layout otherwise consumes the
                    // entire panel even in a bottom-up parent.
                    let height = if status.item.is_some() { 64. } else { 54. };
                    let size = egui::vec2(ui.available_width().min(480.), height);
                    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                        ui.set_width(size.x);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.;
                            ui.add(egui::Spinner::new().size(21.).color(Color32::WHITE));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&status.label).size(18.).color(Color32::WHITE),
                                )
                                .wrap(),
                            );
                        });
                        ui.add_space(5.);
                        let mut parts = Vec::new();
                        if !status.detail.is_empty() {
                            parts.push(status.detail.clone());
                        }
                        if let Some((i, n)) = status.item {
                            parts.push(format!("{i} / {n}"));
                        }
                        if status.elapsed.as_secs_f32() >= 1. {
                            parts.push(format!("{:.1} s", status.elapsed.as_secs_f32()));
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(33.);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(parts.join("    "))
                                        .size(14.)
                                        .color(Color32::from_gray(171)),
                                )
                                .truncate(),
                            );
                        });
                        if let Some((i, n)) = status.item {
                            ui.add_space(4.);
                            ui.horizontal(|ui| {
                                ui.add_space(33.);
                                ui.add(
                                    egui::ProgressBar::new((i - 1) as f32 / n as f32)
                                        .desired_width(ui.available_width().min(318.))
                                        .desired_height(3.)
                                        .fill(Color32::LIGHT_GRAY),
                                );
                            });
                        }
                    });
                }
            });
        });
}

type Loader = Box<
    dyn FnOnce(
            StartupProgress,
            whatever_engine::packing::PromptWindow,
        ) -> anyhow::Result<LoadedGame>
        + Send,
>;

/// Owns the client event loop during loading, then hands the same window and GPU surface to the game.
pub struct ClientBootstrap {
    name: String,
    progress: StartupProgress,
    logs: LogMirror,
    load: Option<Loader>,
    surface: Option<ClientSurface>,
    receiver: Option<Receiver<anyhow::Result<LoadedGame>>>,
    pending: Option<Box<Engine>>,
    running: Option<Box<Engine>>,
    error: Option<anyhow::Error>,
    suspended: bool,
    next_draw: Instant,
}

impl ClientBootstrap {
    pub fn new(
        name: String,
        logs: LogMirror,
        load: impl FnOnce(
            StartupProgress,
            whatever_engine::packing::PromptWindow,
        ) -> anyhow::Result<LoadedGame>
        + Send
        + 'static,
    ) -> Self {
        let progress = StartupProgress::default();
        progress.set("Opening game content");
        Self {
            name,
            logs,
            progress,
            load: Some(Box::new(load)),
            surface: None,
            receiver: None,
            pending: None,
            running: None,
            error: None,
            suspended: false,
            next_draw: Instant::now(),
        }
    }
    pub fn finish(self) -> anyhow::Result<()> {
        self.error.map_or(Ok(()), Err)
    }
    fn begin(&mut self, el: &ActiveEventLoop) -> anyhow::Result<()> {
        let mut surface = ClientSurface::new(el, &self.name)?;
        surface.draw(&self.progress.snapshot(), false)?;
        let (tx, rx) = mpsc::channel();
        let load = self.load.take().context("startup loader already started")?;
        let progress = self.progress.clone();
        let window = whatever_engine::packing::PromptWindow::new(surface.window.clone())?;
        std::thread::Builder::new()
            .name("whatever-startup".into())
            .spawn(move || {
                let result = load(progress, window);
                let _ = tx.send(result);
            })?;
        self.receiver = Some(rx);
        self.surface = Some(surface);
        Ok(())
    }
    fn poll(&mut self, el: &ActiveEventLoop) -> anyhow::Result<()> {
        if let Some(rx) = &self.receiver {
            match rx.try_recv() {
                Ok(game) => {
                    self.receiver = None;
                    let engine =
                        Engine::with_progress(game?, self.logs.clone(), self.progress.clone())?;
                    engine.simulation.ready();
                    self.pending = Some(Box::new(engine));
                }
                Err(TryRecvError::Disconnected) => anyhow::bail!("startup worker stopped"),
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(engine) = &mut self.pending {
            if engine.simulation.is_finished() {
                engine.simulation.shutdown()?;
                el.exit();
                return Ok(());
            }
            if engine
                .simulation
                .shared
                .presentation
                .lock()
                .is_ok_and(|s| s.is_some())
            {
                let mut engine = self.pending.take().context("pending client")?;
                engine.attach(self.surface.take().context("startup surface")?)?;
                self.running = Some(engine);
            }
        }
        Ok(())
    }
    fn fail(&mut self, el: &ActiveEventLoop, error: anyhow::Error) {
        if error.is::<whatever_engine::packing::PasswordCancelled>() {
            el.exit();
            return;
        }
        tracing::error!("startup: {error:#}");
        self.progress.set(format!("{error:#}"));
        self.error = Some(error);
        if let Some(surface) = &self.surface {
            surface.window.request_redraw();
        } else {
            el.exit();
        }
    }
}
impl ApplicationHandler for ClientBootstrap {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.suspended = false;
        if let Some(engine) = &mut self.running {
            engine.resumed(el);
            return;
        }
        if let Some(engine) = &self.pending {
            engine.simulation.set_suspended(false);
        }
        if self.surface.is_none()
            && self.error.is_none()
            && let Err(e) = self.begin(el)
        {
            self.fail(el, e);
        }
    }
    fn suspended(&mut self, el: &ActiveEventLoop) {
        self.suspended = true;
        if let Some(engine) = &mut self.running {
            engine.suspended(el);
        } else if let Some(engine) = &self.pending {
            engine.simulation.set_suspended(true);
        }
    }
    fn device_event(&mut self, el: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if let Some(engine) = &mut self.running {
            engine.device_event(el, id, event);
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(engine) = &mut self.running {
            engine.window_event(el, id, event);
            return;
        }
        let Some(s) = &mut self.surface else {
            return;
        };
        if id != s.window.id() {
            return;
        }
        let _ = s.state.on_window_event(&s.window, &event);
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => s.renderer.resize(size.width, size.height),
            WindowEvent::RedrawRequested if !self.suspended => {
                if let Err(e) = s.draw(&self.progress.snapshot(), self.error.is_some()) {
                    self.error = Some(e);
                    el.exit();
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(engine) = &mut self.running {
            engine.about_to_wait(el);
            return;
        }
        if self.suspended || self.error.is_some() {
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        if let Err(e) = self.poll(el) {
            self.fail(el, e);
            return;
        }
        if let Some(engine) = &mut self.running {
            engine.about_to_wait(el);
            return;
        }
        let now = Instant::now();
        if now >= self.next_draw {
            if let Some(s) = &self.surface {
                s.window.request_redraw();
            }
            self.next_draw = now + std::time::Duration::from_millis(32);
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next_draw));
    }
}
