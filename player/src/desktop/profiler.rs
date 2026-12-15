//! Desktop interaction and storage for the engine profiler. The ordinary F1
//! readout stays independent, as does low-level CSV tracing.
mod details;
mod panel;
#[cfg(test)]
mod tests;
mod window;

use std::path::PathBuf;
use std::thread::JoinHandle;
use whatever_engine::profiler::{History, Summary, TickQueue, now_ms};
use whatever_platform::{NativePlatform, Platform};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Closed,
    Capture,
    Hud,
    Full,
    Separate,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Gpu,
    Cpu,
    Scripts,
    Materials,
    Scene,
    Summary,
}

type Writer = JoinHandle<anyhow::Result<PathBuf>>;

pub(super) struct Profiler {
    secondary: Option<window::Inspector>,
    geometry: Option<window::Geometry>,
    history: History,
    name: String,
    mode: Mode,
    previous: Mode,
    page: Page,
    paused: bool,
    choice: Option<u64>,
    filter: String,
    visible: usize,
    chart: [bool; 4],
    stats: Summary,
    updated: f64,
    status: String,
    directory: PathBuf,
    save_on_exit: bool,
    writer: Option<Writer>,
    request_heap: bool,
    last_save: Option<PathBuf>,
    pub modifiers: winit::keyboard::ModifiersState,
}

impl Profiler {
    pub fn new(name: &str) -> Self {
        let path = std::env::var_os("WHATEVER_PROFILE_DIR")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        let mode = match std::env::var("WHATEVER_PROFILE").as_deref() {
            Ok("window") => Mode::Separate,
            Ok("full") => Mode::Full,
            Ok("hud") => Mode::Hud,
            Ok("capture") => Mode::Capture,
            _ if path.is_some() => Mode::Capture,
            _ => Mode::Closed,
        };
        let capacity = std::env::var("WHATEVER_PROFILE_FRAMES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1200);
        let rate = std::env::var("WHATEVER_PROFILE_HZ")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);
        let history = History::new(capacity, rate);
        Self {
            secondary: None,
            geometry: None,
            history,
            name: name.into(),
            mode,
            previous: if path.is_some() {
                Mode::Capture
            } else {
                Mode::Closed
            },
            page: Page::Gpu,
            paused: false,
            choice: None,
            filter: String::new(),
            visible: 240,
            chart: [true; 4],
            stats: Default::default(),
            updated: -1000.,
            status: String::new(),
            save_on_exit: path.is_some(),
            directory: path.unwrap_or_else(|| {
                NativePlatform::local_data()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("Whatever")
                    .join("Profiles")
            }),
            writer: None,
            request_heap: false,
            last_save: None,
            modifiers: Default::default(),
        }
    }

    pub fn interactive(&self) -> bool {
        self.mode == Mode::Full
    }
    pub fn recording(&self) -> bool {
        self.mode != Mode::Closed && !self.paused
    }

    fn move_inspector(&mut self) {
        if matches!(self.mode, Mode::Closed | Mode::Capture) {
            self.previous = self.mode;
        }
        self.mode = if self.mode == Mode::Separate {
            Mode::Full
        } else {
            Mode::Separate
        };
    }

    pub fn toggle(&mut self, escape: bool) {
        if !escape && self.modifiers.control_key() && self.modifiers.shift_key() {
            self.move_inspector();
            return;
        }
        if !escape && self.modifiers.control_key() {
            self.save();
            return;
        }
        let hud = !escape && self.modifiers.shift_key();
        self.mode = if hud {
            if self.mode == Mode::Hud {
                self.previous
            } else {
                Mode::Hud
            }
        } else if matches!(self.mode, Mode::Full | Mode::Separate) {
            self.previous
        } else {
            if self.mode != Mode::Hud {
                self.previous = self.mode;
            }
            Mode::Full
        };
        if !self.interactive() {
            self.paused = false;
            self.choice = None;
        }
    }

    pub fn update(&mut self, queue: &TickQueue) {
        if self.recording() && std::mem::take(&mut self.request_heap) {
            queue.request_heap();
        }
        queue.enable(self.recording());
        if self.recording() || matches!(self.mode, Mode::Full | Mode::Separate) {
            self.history.ingest_ticks(queue);
        }
        if self.writer.as_ref().is_some_and(JoinHandle::is_finished) {
            self.finish_export();
        }
    }

    pub fn history(&mut self) -> &mut History {
        &mut self.history
    }

    fn save(&mut self) {
        if self.writer.is_some() {
            return;
        }
        if self.history.frames.is_empty() {
            self.status = "Record a frame first".into();
            return;
        }
        let h = self.history.clone();
        let name = self.name.clone();
        let dir = self.directory.clone();
        self.status = "Writing capture…".into();
        self.last_save = None;
        match std::thread::Builder::new()
            .name("profile-export".into())
            .spawn(move || h.export(&dir, &name))
        {
            Ok(worker) => self.writer = Some(worker),
            Err(e) => self.status = format!("Capture failed · {e}"),
        }
    }
    fn finish_export(&mut self) {
        if let Some(worker) = self.writer.take() {
            match worker
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("export thread stopped")))
            {
                Ok(dir) => {
                    self.status = "Saved capture".into();
                    tracing::info!(path=%dir.display(),"profile saved");
                    self.last_save = Some(dir.join("index.html"));
                }
                Err(e) => {
                    self.status = format!("Capture failed · {e}");
                    tracing::error!("profile export: {e:#}");
                }
            }
        }
    }
    pub fn draw(&mut self, ctx: &egui::Context) {
        if !matches!(self.mode, Mode::Full | Mode::Hud) {
            return;
        }
        self.display(ctx);
    }
    fn display(&mut self, ctx: &egui::Context) {
        let now = now_ms();
        if now - self.updated > 180. {
            self.stats = self.history.summary(self.visible);
            self.updated = now;
        }
        match self.mode {
            Mode::Full | Mode::Separate => self.panel(ctx),
            Mode::Hud => self.hud(ctx),
            _ => {}
        }
    }
}
impl Drop for Profiler {
    fn drop(&mut self) {
        self.finish_export();
        if self.save_on_exit && !self.history.frames.is_empty() {
            match self.history.export(&self.directory, &self.name) {
                Ok(path) => tracing::info!(path=%path.display(),"profile saved at shutdown"),
                Err(e) => tracing::error!("shutdown capture failed: {e:#}"),
            }
        }
    }
}
