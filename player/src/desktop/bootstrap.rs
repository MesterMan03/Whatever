use super::*;
use anyhow::Context;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use whatever_engine::runtime::StartupProgress;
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
        window.set_visible(true);
        if std::env::var_os("WHATEVER_EDITOR_EMBEDDED").is_none() {
            window.focus_window();
        }
        Ok(Self {
            window,
            renderer,
            ctx,
            state,
        })
    }
    fn draw(&mut self, name: &str, status: &str, failed: bool) -> anyhow::Result<()> {
        let input = self.state.take_egui_input(&self.window);
        let output = self.ctx.run(input, |ctx| splash(ctx, name, status, failed));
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

/// All artwork uses the built-in font and primitives so it can render before packs unlock.
pub(super) fn splash(ctx: &egui::Context, name: &str, status: &str, failed: bool) {
    use egui::{Color32 as C, FontId, RichText, Stroke, pos2};
    let ink = C::from_rgb(15, 21, 30);
    let muted = C::from_rgb(154, 174, 189);
    let accent = if failed {
        C::from_rgb(255, 154, 124)
    } else {
        C::from_rgb(98, 222, 193)
    };
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(ink))
        .show(ctx, |ui| {
            let r = ui.max_rect();
            let width = (r.width() - 48.).clamp(64., 580.);
            let x = r.center().x - width * 0.5;
            let y = r.center().y;
            let t = ctx.input(|i| i.time) as f32;
            let painter = ui.painter();
            if !failed {
                // Moving spline traces; their position is decorative, never an estimate of progress.
                for row in 0..5 {
                    let mut points = Vec::with_capacity(97);
                    for i in 0..=96 {
                        let u = i as f32 / 96.;
                        let env = (u * std::f32::consts::PI).sin().powi(2);
                        let wave = (10. * u - t * 1.65 + row as f32 * 0.45).sin() * env;
                        points.push(pos2(x + u * width, y - 14. + wave * 20. + row as f32 * 3.));
                    }
                    painter.add(egui::Shape::line(
                        points,
                        Stroke::new(1.3_f32, C::from_rgb(32, 90 + row * 25, 100 + row * 16)),
                    ));
                }
            }
            let top = (y - 107.).max(r.top() + 7.);
            painter.text(
                pos2(x, top),
                egui::Align2::LEFT_TOP,
                "WHATEVER  /  ENGINE",
                FontId::monospace(12.),
                accent,
            );
            let title_size = (width / (name.chars().count().max(1) as f32 * 0.62)).clamp(17., 39.);
            painter.text(
                pos2(x, top + 22.),
                egui::Align2::LEFT_TOP,
                name,
                FontId::proportional(title_size),
                C::WHITE,
            );
            let mut area = egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
                pos2(x, y + 21.),
                pos2(x + width, r.bottom()),
            ));
            area = area.layout(egui::Layout::top_down(egui::Align::Min));
            ui.scope_builder(area, |ui| {
                ui.label(
                    RichText::new(if failed { "STARTUP FAILED" } else { "LOADING" })
                        .monospace()
                        .size(11.)
                        .color(accent),
                );
                ui.label(RichText::new(status).size(18.).color(C::WHITE));
                ui.label(
                    RichText::new(if failed {
                        "Close this window to exit."
                    } else {
                        "Reticulating splines…"
                    })
                    .size(12.)
                    .color(muted),
                );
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
        surface.draw(&self.name, &self.progress.label(), false)?;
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
                if let Err(e) = s.draw(&self.name, &self.progress.label(), self.error.is_some()) {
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
