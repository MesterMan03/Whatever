mod api;
mod host;
pub mod ipc;
mod render_updates;
mod runtime;
mod sdk;
pub(crate) use runtime::ScriptPackage;
pub(crate) use runtime::bake_sources;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use runtime::compile_with_packs;
pub(crate) use sdk::read_sdk;

pub use whatever_script_vm::{EmbeddedLimits, EmbeddedRuntime, MixinTarget};

pub use api::{EngineContext, dispatch};
#[cfg_attr(target_arch = "wasm32", path = "web_storage.rs")]
mod storage;
pub use host::ScriptHost;
pub use render_updates::RenderCommand;
pub use runtime::{bind_target_types, compile_sources, inspect_components, load_component_types};
#[cfg(not(target_arch = "wasm32"))]
pub use storage::mod_data_root;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use storage::resolve_mod_data_path;
