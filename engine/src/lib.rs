// The UWP build checks Send through deeply nested wgpu command buffers.
#![cfg_attr(target_vendor = "uwp", recursion_limit = "256")]

// Keep graphics dependencies in their own shared library to fit Windows' export limit.
#[cfg(feature = "shared-render-deps")]
use whatever_render_deps as _;

pub mod audio;
pub mod console;
pub mod debug;
pub mod ecs;
pub use whatever_platform::gamepad;
pub mod lighting;
pub mod logging;
pub mod mods;
pub mod network;
pub mod packing;
pub mod physics;
pub mod presentation;
pub mod project;
pub mod renderer;
pub mod runtime;
pub mod sandbox;
pub mod scene;
pub mod schema;
pub mod script;
pub mod vfs;
pub mod watchdog;

/// Source checkout root, used only for development defaults and integration fixtures.
pub fn development_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}
