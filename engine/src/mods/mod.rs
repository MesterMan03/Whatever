#[cfg(test)]
mod change_tests;
mod changes;
mod delta;
pub use changes::{Content, Patch, begin_change, begin_patch, workspace_files};
pub(crate) use changes::{ScriptEdits, compile_changes, compile_stage};
pub use delta::{changed_lines, encode_png, preview_png, recolor_png};
mod loader;
mod manifest;
pub(crate) mod meta;
mod profile;
mod registry;

pub use loader::discover_and_load;
pub use manifest::ModManifest;
pub use meta::{GameInfo, GameMeta, GameSettings};
pub use registry::ModRegistry;

#[cfg(target_arch = "wasm32")]
pub(crate) use registry::LoadedMod;
