#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum CloseStrategy {
    Auto,
    Manual,
}

#[derive(Debug, Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct AudioMetadata {
    pub duration_ms: Option<u64>,
    pub sample_rate: u32,
    pub channels: u16,
}

#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct AudioState {
    pub position_ms: u64,
    pub volume: f32,
    pub speed: f32,
    pub is_playing: bool,
    pub is_looping: bool,
}

#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct LoadOpts {
    pub seek_ms: u64,
    pub play: bool,
    pub volume: f32,
    pub speed: f32,
    pub loop_: bool,
    pub close_strategy: CloseStrategy,
}
