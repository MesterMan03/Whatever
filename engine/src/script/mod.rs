mod api;
mod host;
pub mod ipc;
mod render_updates;
mod runtime;
mod sdk;
pub(crate) use runtime::bake_sources;
pub(crate) use runtime::compile_with_packs;
pub(crate) use sdk::read_sdk;

pub use whatever_script_vm::{EmbeddedLimits, EmbeddedRuntime, MixinTarget};

pub use api::{EngineContext, dispatch, mod_data_root};
pub use host::ScriptHost;
pub use render_updates::RenderCommand;
pub use runtime::{bind_target_types, compile_sources, inspect_components, load_component_types};
