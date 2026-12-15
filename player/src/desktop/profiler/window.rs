//! Detached desktop inspector. Owns only a UI surface and egui state.
//! All graph data, filters, selection and export state live on Profiler.
use super::{Mode, Profiler};
use crate::desktop::FrameAcquirer;
use anyhow::{Context, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};
use whatever_engine::renderer::WgpuContext;
use winit::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

// Refresh the graph independently. A slow or occluded second display must
// never impose its swapchain's acquire wait on the game thread.
const INTERVAL: Duration = Duration::from_millis(33);
type Position = PhysicalPosition<i32>;
type Size = PhysicalSize<u32>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Geometry {
    position: Position,
    size: Size,
}

impl Geometry {
    fn centered(origin: Position, screen: Size, scale: f64) -> Self {
        let w = ((1120. * scale) as u32).min(screen.width.saturating_sub(56).max(1));
        let h = ((770. * scale) as u32).min(screen.height.saturating_sub(112).max(1));
        let position = Position::new(
            origin.x + screen.width.saturating_sub(w) as i32 / 2,
            origin.y + screen.height.saturating_sub(h) as i32 / 3,
        );
        Self {
            position,
            size: Size::new(w, h),
        }
    }
    fn reachable(self, origin: Position, screen: Size) -> bool {
        // Keep the title bar accessible after a monitor is disconnected.
        let dx = self.position.x - origin.x;
        let dy = self.position.y - origin.y;
        dx >= 0 && dy >= 0 && dx + 160 < screen.width as i32 && dy + 40 < screen.height as i32
    }
    fn choose(main: &Window, previous: Option<Self>) -> Option<Self> {
        let current = main.current_monitor();
        let monitors: Vec<_> = main.available_monitors().collect();
        if let Some(window) =
            previous.filter(|g| monitors.iter().any(|m| g.reachable(m.position(), m.size())))
        {
            return Some(window);
        }
        let monitor = monitors
            .iter()
            .find(|m| Some(*m) != current.as_ref())
            .or(current.as_ref())?;
        Some(Self::centered(
            monitor.position(),
            monitor.size(),
            monitor.scale_factor(),
        ))
    }
}

pub(super) struct Inspector {
    window: Arc<Window>,
    graphics: WgpuContext,
    acquire: FrameAcquirer,
    ui: egui::Context,
    state: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    next: Instant,
    occluded: bool,
    modifiers: winit::keyboard::ModifiersState,
}

impl Inspector {
    fn open(
        event_loop: &ActiveEventLoop,
        main: &Window,
        gpu: &WgpuContext,
        name: &str,
        geometry: Option<Geometry>,
    ) -> Result<Self> {
        let background = std::env::var_os("WHATEVER_BACKGROUND_TEST").is_some();
        let mut attrs = Window::default_attributes()
            .with_title(format!("Frame profiler · {name}"))
            .with_visible(false)
            .with_active(false)
            .with_inner_size(LogicalSize::new(1120., 770.))
            .with_min_inner_size(LogicalSize::new(640., 440.));
        if let Some(place) = Geometry::choose(main, geometry) {
            attrs = attrs
                .with_position(place.position)
                .with_inner_size(place.size);
        }
        #[cfg(windows)]
        if background {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs
                .with_skip_taskbar(true)
                .with_inner_size(Size::new(1120, 770))
                .with_position(Position::new(-23500, -20000));
        }
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .context("create profiler window")?,
        );
        let size = window.inner_size();
        let graphics = gpu.auxiliary_surface(window.clone(), [size.width, size.height])?;
        let acquire = FrameAcquirer::spawn(&graphics, window.clone())?;
        let ui = egui::Context::default();
        let state = egui_winit::State::new(
            ui.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        let renderer =
            egui_wgpu::Renderer::new(&graphics.device, graphics.config.format, None, 1, false);
        if !background || cfg!(windows) {
            window.set_visible(true);
        }
        Ok(Self {
            graphics,
            window,
            acquire,
            state,
            renderer,
            ui,
            next: Instant::now(),
            occluded: false,
            modifiers: Default::default(),
        })
    }

    fn location(&self) -> Option<Geometry> {
        if self.window.is_minimized() == Some(true) || self.window.is_maximized() {
            return None;
        }
        Some(Geometry {
            position: self.window.outer_position().ok()?,
            size: self.window.inner_size(),
        })
    }

    // Busy games can starve the second window's WM_PAINT, especially when
    // the game has focus and continuously requests redraws. Treat the OS
    // redraw as a wake-up hint. Always drain completed frames from the
    // event-loop tick as well. take_ready consumes each result exactly once.
    fn drain(&mut self, profiler: &mut Profiler) -> Result<()> {
        if self.acquire.pending
            && let Some(result) = self.acquire.take_ready()?
            && !self.hidden()
            && let Some(frame) = self.graphics.resolve_frame(result)?
        {
            self.paint(profiler, frame.output);
        }
        Ok(())
    }

    fn hidden(&self) -> bool {
        self.window.is_minimized() == Some(true) || (self.occluded && !cfg!(windows))
    }

    fn poll(&mut self, profiler: &mut Profiler) -> Result<()> {
        self.drain(profiler)?;
        if profiler.mode != Mode::Separate || self.acquire.pending || Instant::now() < self.next {
            return Ok(());
        }
        self.next = Instant::now() + INTERVAL;
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.hidden() {
            return Ok(());
        }
        let config = &self.graphics.config;
        if config.width != size.width || config.height != size.height {
            self.graphics.resize(size.width, size.height);
        }
        self.acquire.request()
    }

    fn event(&mut self, profiler: &mut Profiler, event: WindowEvent) -> Result<()> {
        match &event {
            WindowEvent::CloseRequested => {
                profiler.mode = Mode::Full;
                return Ok(());
            }
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::Focused(false) => self.modifiers = Default::default(),
            WindowEvent::KeyboardInput { event, .. }
                if !event.repeat && event.state == ElementState::Pressed =>
            {
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::F3) => {
                        let game = std::mem::replace(&mut profiler.modifiers, self.modifiers);
                        profiler.toggle(false);
                        profiler.modifiers = game;
                        return Ok(());
                    }
                    PhysicalKey::Code(KeyCode::Escape) => {
                        profiler.mode = Mode::Full;
                        return Ok(());
                    }
                    _ => {}
                }
            }
            WindowEvent::Occluded(hidden) => {
                self.occluded = *hidden;
                if !hidden {
                    self.next = Instant::now();
                }
            }
            WindowEvent::RedrawRequested => return self.drain(profiler),
            _ => {}
        }
        if self.state.on_window_event(&self.window, &event).repaint {
            self.next = Instant::now();
        }
        Ok(())
    }

    fn paint(&mut self, profiler: &mut Profiler, frame: wgpu::SurfaceTexture) {
        let input = self.state.take_egui_input(&self.window);
        let output = self.ui.run(input, |ctx| profiler.display(ctx));
        self.state
            .handle_platform_output(&self.window, output.platform_output);
        let jobs = self.ui.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [frame.texture.width(), frame.texture.height()],
            pixels_per_point: output.pixels_per_point,
        };
        let device = &self.graphics.device;
        let queue = &self.graphics.queue;
        for (id, delta) in &output.textures_delta.set {
            self.renderer.update_texture(device, queue, *id, delta);
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("detached profiler"),
        });
        let staging = self
            .renderer
            .update_buffers(device, queue, &mut encoder, &jobs, &screen);
        let view = frame.texture.create_view(&Default::default());
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("profiler interface"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &jobs, &screen);
        }
        queue.submit(staging.into_iter().chain([encoder.finish()]));
        self.window.pre_present_notify();
        frame.present();
        for id in output.textures_delta.free {
            self.renderer.free_texture(&id);
        }
    }
}

impl Profiler {
    pub(super) fn window_failed(&mut self, error: anyhow::Error) {
        tracing::warn!("separate profiler unavailable: {error:#}");
        self.status = format!("Could not open a separate window · {error}");
        self.mode = Mode::Full;
    }

    pub(crate) fn update_window(&mut self, el: &ActiveEventLoop, main: &Window, gpu: &WgpuContext) {
        if self.mode != Mode::Separate {
            if let Some(previous) = self.secondary.take() {
                self.geometry = previous.location().or(self.geometry);
                previous.window.set_visible(false);
            }
            return;
        }
        if self.secondary.is_none() {
            match Inspector::open(el, main, gpu, &self.name, self.geometry) {
                Ok(window) => self.secondary = Some(window),
                Err(error) => {
                    self.window_failed(error);
                    return;
                }
            }
        }
        if let Some(mut window) = self.secondary.take() {
            if let Err(error) = window.poll(self) {
                self.window_failed(error);
            }
            self.secondary = Some(window);
        }
    }

    pub(crate) fn window_event(&mut self, id: WindowId, event: WindowEvent) {
        if self.mode == Mode::Separate
            && self.secondary.as_ref().is_some_and(|s| s.window.id() == id)
            && let Some(mut window) = self.secondary.take()
        {
            if let Err(error) = window.event(self, event) {
                self.window_failed(error);
            }
            self.secondary = Some(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_on_negative_coordinates_and_recovers_removed_displays() {
        let left = Position::new(-1920, 0);
        let primary = Position::new(0, 0);
        let screen = Size::new(1920, 1080);
        let g = Geometry::centered(left, screen, 1.0);
        assert!(g.reachable(left, screen));
        assert!(!g.reachable(primary, screen));
        assert!(g.position.x + (g.size.width as i32) < 0);
        let hdpi = Geometry::centered(primary, screen, 2.0);
        assert!(hdpi.size.height < screen.height && hdpi.size.width < screen.width);
    }
}
