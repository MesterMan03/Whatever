#[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
mod iphone;
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
pub mod manager;
mod types;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod voice;

#[allow(unused_imports)]
pub use manager::AudioMetadata;
pub use manager::{AudioManager, CloseStrategy};
#[cfg(not(target_arch = "wasm32"))]
mod sequence;
