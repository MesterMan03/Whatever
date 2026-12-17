use super::*;
use std::{sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let start = || -> Result<()> {
        let local = app
            .internal_data_path()
            .context("missing private app directory")?;
        let root = local.join("Game");
        let assets = app.asset_manager();
        let requested = match assets.open(c"script-vm") {
            Some(mut asset) => std::str::from_utf8(asset.buffer()?)?.parse()?,
            None => whatever_engine::project::ScriptVm::Wasm,
        };
        // The pinned JSC build has 16 KB ELF alignment, but its allocator
        // still protects 4 KB pages. Check before the first context is created.
        unsafe extern "C" {
            fn getpagesize() -> std::ffi::c_int;
        }
        let page_size = unsafe { getpagesize() };
        let vm = if requested == whatever_engine::project::ScriptVm::JscTrusted && page_size != 4096
        {
            whatever_engine::project::ScriptVm::Wasm
        } else {
            requested
        };
        whatever_engine::project::set_android_script_vm(vm)?;
        let mut archive = assets.open(c"game.zip").context("missing game.zip")?;
        let mut identity = assets.open(c"game.sha256").context("missing game.sha256")?;
        let marker = root.join(".installed");
        if std::fs::read(&marker).ok().as_deref() != Some(identity.buffer()?) {
            // The archive is a read-only APK asset. Only replace our private, disposable game copy.
            let stage = local.join("Game.install");
            if stage.exists() {
                std::fs::remove_dir_all(&stage)?;
            }
            std::fs::create_dir_all(&stage)?;
            zip::ZipArchive::new(std::io::Cursor::new(archive.buffer()?))?.extract(&stage)?;
            std::fs::write(stage.join(".installed"), identity.buffer()?)?;
            if root.exists() {
                std::fs::remove_dir_all(&root)?;
            }
            std::fs::rename(stage, &root)?;
        }
        let event_loop = EventLoop::builder().with_android_app(app).build()?;
        let player = Player::load(root, local)?;
        if requested != vm {
            tracing::warn!(
                page_size,
                "Using the bundled QuickJS fallback for this Android page size"
            );
        }
        let mut app = Android {
            player,
            window: None,
        };
        event_loop.run_app(&mut app)?;
        Ok(())
    };
    if let Err(e) = start() {
        eprintln!("Whatever startup: {e:#}");
    }
}

struct Android {
    player: Player,
    window: Option<Arc<Window>>,
}
impl Android {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(events.create_window(Window::default_attributes())?);
        self.player
            .attach(NativePlatform::create_surface(window.clone())?)?;
        self.player.input.resize(&self.player.simulation, &window);
        self.player.activate();
        window.request_redraw();
        self.window = Some(window);
        Ok(())
    }
}
impl ApplicationHandler for Android {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if let Err(e) = self.open(events) {
            tracing::error!("Mobile display: {e:#}");
            events.exit();
        }
    }
    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.player.suspend();
        self.player.renderer = None;
        self.window = None;
        events.set_control_flow(ControlFlow::Wait);
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = &self.window else {
            return;
        };
        if window.id() != id {
            return;
        }
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                if let Some(renderer) = self.player.renderer.as_mut() {
                    renderer.resize(size.width, size.height);
                }
                self.player.input.resize(&self.player.simulation, window);
            }
            WindowEvent::Focused(focus) => {
                if !focus {
                    self.player.input.cancel(&self.player.simulation);
                }
                if let Ok(mut input) = self.player.simulation.shared.input.lock() {
                    input.unfocused = !focus;
                }
                self.player.simulation.set_focused(focus);
            }
            WindowEvent::Touch(t) if self.player.active => {
                self.player.input.touch(&self.player.simulation, t)
            }
            WindowEvent::RedrawRequested if self.player.active => match self.player.draw() {
                Ok(true) => {}
                Ok(false) => events.exit(),
                Err(e) => {
                    tracing::error!("Mobile frame: {e:#}");
                    events.exit();
                }
            },
            _ => {}
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.player.active
            && let Some(window) = &self.window
        {
            if let Some(deadline) = self
                .player
                .scene
                .clock
                .deadline()
                .filter(|t| *t > Instant::now())
            {
                events.set_control_flow(ControlFlow::WaitUntil(deadline));
            } else {
                events.set_control_flow(ControlFlow::Poll);
                window.request_redraw();
            }
        }
    }
}
