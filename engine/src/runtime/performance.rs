use serde::{Deserialize, Serialize};
/// Counts cover a single screen frame. GPU measurements arrive asynchronously.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReflectionStats {
    pub candidates: u32,
    pub occluded: u32,
    pub visible: u32,
    pub planes: u32,
    pub cached: u32,
    pub deferred: u32,
    pub passes: u32,
    pub pixels: u32,
    pub draws: u32,
    pub triangles: u32,
    pub source_triangles: u32,
    pub meshes: u32,
    pub culled_meshes: u32,
    pub lod_meshes: u32,
    pub dropped: u32,
    pub prepare_ms: f64,
    pub encode_ms: f64,
    pub gpu_frame: Option<u64>,
    pub gpu_ms: Option<f64>,
}

/// Native CPU timings in milliseconds. GPU execution is deliberately not inferred from submission.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FrameTimings {
    pub frame_number: u64,
    #[serde(default)]
    pub presented_frames: u64,
    #[serde(default)]
    pub generated_frames: u64,
    #[serde(default)]
    pub render_width: u32,
    #[serde(default)]
    pub render_height: u32,
    #[serde(default)]
    pub upscaler: String,
    #[serde(default)]
    pub frame_generator: String,
    #[serde(default)]
    pub requested_upscaler: crate::renderer::Upscaler,
    pub frame_ms: f64,
    pub cpu_ms: f64,
    pub acquire_ms: f64,
    pub encode_ms: f64,
    pub submit_ms: f64,
    pub present_ms: f64,
    pub draw_calls: u32,
    #[serde(default)]
    pub unbatched_draw_calls: u32,
    pub width: u32,
    pub height: u32,
    pub vsync: bool,
    pub fps_cap: Option<f64>,
    pub adapter: String,
    pub gpu_ms: Option<f64>,
    #[serde(default)]
    pub gpu_frame: Option<u64>,
    #[serde(default)]
    pub lighting: crate::renderer::LightStats,
    #[serde(default)]
    pub reflections: ReflectionStats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TickTimings {
    #[serde(default)]
    pub profiling: bool,
    pub tick_number: u64,
    pub tick_rate: f64,
    pub total_ms: f64,
    pub scripts_ms: f64,
    pub commands_ms: f64,
    pub physics_ms: f64,
    pub presentation_ms: f64,
    pub snapshot_ms: f64,
    pub snapshot_bytes: usize,
    pub commands: usize,
    pub entities: usize,
    pub hosts: usize,
    pub build: String,
    pub platform: String,
    pub frame: Option<FrameTimings>,
}
pub fn elapsed(start: web_time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
