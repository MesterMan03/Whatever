// The UWP build checks Send through deeply nested wgpu command buffers.
#![cfg_attr(target_vendor = "uwp", recursion_limit = "256")]

// Keep graphics dependencies in their own shared library to fit Windows' export limit.
// rustdoc only needs the public crates. Resolving the DLL anchor can crash
// the Windows doctest collector before it reads any examples.
#[cfg(all(not(doc), feature = "shared-render-deps", not(target_arch = "wasm32")))]
use whatever_render_deps as _;

pub mod audio;
pub mod console;
pub mod cooking;
pub mod debug;
mod discord;
pub mod ecs;
mod game_services;
pub use whatever_platform::gamepad;
pub mod lighting;
#[cfg_attr(target_arch = "wasm32", path = "logging_web.rs")]
pub mod logging;
pub mod mods;
#[cfg_attr(target_arch = "wasm32", path = "network/web.rs")]
pub mod network;
pub mod packing;
pub mod physics;
pub mod presentation;
pub mod profiler;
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
