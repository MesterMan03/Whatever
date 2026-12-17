mod bake;
mod branding;
mod deployment;
pub(crate) use deployment::{copy_tree as copy_export_tree, write_game_meta};
mod files;
mod installation;
pub use files::resource_uri;
mod kit;
mod library;
mod library_archive;
#[cfg(test)]
mod library_tests;
pub use library::{AssetLibrary, LibraryImport, LibraryManifest};
mod manifest;
mod platform;
pub use platform::{AndroidSettings, DiscordSettings, PlatformSettings};
mod scaffold;
mod sdk;
mod starter;
pub use sdk::{bind_sdk, configure_types, installed_sdk};
pub use starter::{import_starter, starter_library};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod workflow_tests;

pub use branding::{default_icon_rgba, game_icon};
pub use deployment::{RuntimeFiles, export, export_files, launcher_name, publish};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use installation::installed_script_vm;
#[cfg(target_os = "android")]
pub use installation::set_android_script_vm;
pub use installation::{JSC_LIBRARIES, development_resource, distribution_root};
pub use kit::{archive_game, check_kit, create_runtime_kit};
pub use manifest::{BuildSettings, BuildTarget, Project, ScriptVm};
pub use scaffold::{ModOptions, create_mod, create_project, default_core};
pub use whatever_platform::paths::{display_path, portable_path};

mod web;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::load_web_bundle;
#[cfg(not(target_arch = "wasm32"))]
pub use web::write_web_bundle;
