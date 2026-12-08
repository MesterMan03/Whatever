// Keep graphics dependencies in their own shared library to fit Windows' export limit.
#[cfg(not(target_vendor = "uwp"))]
use whatever_render_deps as _;

pub mod audio;
pub mod console;
pub mod cursor;
pub mod debug;
pub mod ecs;
#[cfg(not(target_vendor = "uwp"))]
pub mod engine;
pub mod gamepad;
pub mod input;
pub mod logging;
pub mod mods;
pub mod network;
pub mod packing;
pub mod physics;
mod presentation;
pub mod project;
pub mod renderer;
pub mod runtime;
pub mod sandbox;
pub mod scene;
pub mod schema;
pub mod script;
#[cfg(target_vendor = "uwp")]
mod uwp;
pub mod vfs;
pub mod watchdog;

/// Source checkout root, used only for development defaults and integration fixtures.
pub fn development_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}
