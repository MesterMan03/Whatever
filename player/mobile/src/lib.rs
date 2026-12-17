#![cfg(any(target_os = "android", target_os = "ios"))]
//! The app owns the surface lifetime. The simulation survives loss of a native window.
mod input;
mod scene;

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::time::Instant;
use whatever_engine::{
    logging,
    renderer::{Renderer, WgpuContext},
    runtime::*,
};
use whatever_platform::{NativePlatform, Platform};
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;
struct Player {
    simulation: SimulationHandle,
    scene: scene::Scene,
    renderer: Option<Renderer>,
    input: input::Contacts,
    active: bool,
    stats: Option<FrameStats>,
    mirror: logging::LogMirror,
}

// Android can launch a new NativeActivity in the same process after Quit.
// The tracing subscriber and its output buffers live for the whole process.
fn player_logs(local: &std::path::Path) -> Result<(logging::SharedLogWriter, logging::LogMirror)> {
    type Logs = (logging::SharedLogWriter, logging::LogMirror);
    static LOGS: std::sync::Mutex<Option<Logs>> = std::sync::Mutex::new(None);
    let mut logs = LOGS
        .lock()
        .map_err(|_| anyhow::anyhow!("mobile logging lock poisoned"))?;
    if let Some(pair) = &*logs {
        return Ok(pair.clone());
    }
    let mirror = logging::LogMirror::default();
    let writer = logging::init(local, mirror.clone())?;
    *logs = Some((writer.clone(), mirror.clone()));
    Ok((writer, mirror))
}

impl Player {
    fn load(root: PathBuf, local: PathBuf) -> Result<Self> {
        whatever_platform::mobile::set_data_directory(local.clone());
        let (writer, mirror) = player_logs(&local)?;
        let progress = StartupProgress::default();
        let opts = LaunchOptions {
            mode: Some(RuntimeMode::Client),
            ..Default::default()
        };
        let game = GameSource::open(&opts, &root)?.load(
            &whatever_engine::debug::DebugConfig::from_args(&[]),
            writer,
            None,
            &progress,
        )?;
        let vfs = game.vfs.clone();
        let simulation = SimulationHandle::spawn_with_progress(game, progress.clone())?;
        Ok(Self {
            scene: scene::Scene::new(vfs, progress),
            simulation,
            renderer: None,
            input: input::Contacts::default(),
            active: false,
            stats: None,
            mirror,
        })
    }
    fn attach(&mut self, surface: whatever_platform::PresentationSurface) -> Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let ctx = runtime.block_on(WgpuContext::new(surface))?;
        tracing::info!(
            "Mobile graphics: {} queue={}",
            ctx.adapter_name,
            ctx.config.desired_maximum_frame_latency
        );
        let mut renderer = runtime.block_on(Renderer::new(ctx))?;
        #[cfg(target_os = "android")]
        if whatever_platform::mobile::debug_value(c"debug.whatever.stats") == Some(2) {
            renderer.set_profiling(true);
        }
        self.scene.restore(&mut renderer);
        self.renderer = Some(renderer);
        Ok(())
    }
    fn activate(&mut self) {
        if self.active {
            return;
        }
        self.active = true;
        self.stats = whatever_platform::mobile::stats_enabled().then(FrameStats::new);
        self.simulation.set_suspended(false);
        self.simulation.set_focused(true);
        self.simulation.ready();
    }
    fn suspend(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.input.cancel(&self.simulation);
        if let Ok(mut input) = self.simulation.shared.input.lock() {
            input.controllers.retain_pads(|_| false);
        }
        self.simulation.set_focused(false);
        self.simulation.set_suspended(true);
    }
    fn draw(&mut self) -> Result<bool> {
        if let Ok(mut mirror) = self.mirror.lock() {
            mirror.clear();
        }
        let renderer = self.renderer.as_mut().context("missing display")?;
        let keep = self
            .scene
            .draw(&mut self.simulation, renderer, &mut self.input)?;
        if let Some(stats) = &mut self.stats {
            stats.record(&renderer.timings);
        }
        Ok(keep)
    }
}

struct FrameStats {
    start: Instant,
    last: u64,
    intervals: Vec<f64>,
    acquire: f64,
    encode: f64,
    submit: f64,
    present: f64,
}

impl FrameStats {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            last: 0,
            intervals: Vec::with_capacity(150),
            acquire: 0.,
            encode: 0.,
            submit: 0.,
            present: 0.,
        }
    }
    fn record(&mut self, f: &FrameTimings) {
        if self.last == f.presented_frames {
            return;
        }
        self.last = f.presented_frames;
        self.intervals.push(f.frame_ms);
        self.acquire += f.acquire_ms;
        self.encode += f.encode_ms;
        self.submit += f.submit_ms;
        self.present += f.present_ms;
        let secs = self.start.elapsed().as_secs_f64();
        if secs < 2. {
            return;
        }
        self.intervals.sort_unstable_by(f64::total_cmp);
        let n = self.intervals.len() as f64;
        let p95 = self.intervals[(n * 0.95).ceil() as usize - 1];
        tracing::info!(
            "{} frames fps={:.1} p95_ms={p95:.2} acquire_ms={:.2} encode_ms={:.2} submit_ms={:.2} present_ms={:.2} draws={} scene={}x{} output={}x{} gpu_ms={:?}",
            if cfg!(target_os = "ios") {
                "iOS"
            } else {
                "Android"
            },
            n / secs,
            self.acquire / n,
            self.encode / n,
            self.submit / n,
            self.present / n,
            f.draw_calls,
            f.render_width,
            f.render_height,
            f.width,
            f.height,
            f.gpu_ms
        );
        self.start = Instant::now();
        self.intervals.clear();
        self.acquire = 0.;
        self.encode = 0.;
        self.submit = 0.;
        self.present = 0.;
    }
}
