#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
pub mod manager;
mod types;

#[allow(unused_imports)]
pub use manager::AudioMetadata;
pub use manager::{AudioManager, CloseStrategy};
