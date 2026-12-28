//! Retained mod graphics. The simulation owns immutable descriptions. GPU objects
//! live on the render thread and are never handed to scripts.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod benchmark;
mod device;
pub(super) mod includes;
mod memory;
mod pipeline;
mod program;
#[cfg(not(target_arch = "wasm32"))]
mod readback;
mod spec;
mod state;
pub(crate) use device::Backend;
pub(crate) use state::Graphics;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
