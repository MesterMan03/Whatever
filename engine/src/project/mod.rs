mod bake;
mod branding;
mod deployment;
pub(crate) use deployment::{copy_tree as copy_export_tree, write_game_meta};
mod files;
mod installation;
pub use files::resource_uri;
mod kit;
#[cfg(not(target_os = "ios"))]
mod library;
#[cfg(not(target_os = "ios"))]
mod library_archive;
#[cfg(test)]
mod library_tests;
#[cfg(not(target_os = "ios"))]
pub use library::{AssetLibrary, LibraryImport, LibraryManifest};
mod macos;
mod manifest;
mod platform;
pub use platform::{
    AndroidSettings, AppleSettings, DiscordSettings, MacosSettings, MicrosoftStoreSettings,
    PlatformSettings, SteamSettings,
};
mod scaffold;
mod sdk;
#[cfg(not(target_os = "ios"))]
mod starter;
#[cfg(not(target_os = "ios"))]
pub mod steam_sdk;
pub use sdk::{bind_sdk, configure_types, installed_sdk};
#[cfg(not(target_os = "ios"))]
pub use starter::{import_starter, starter_library};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod workflow_tests;

pub use branding::{default_icon_rgba, game_icon};
pub use deployment::{
    RuntimeFiles, export, export_files, export_files_with, launcher_name, publish,
};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use installation::installed_script_vm;
#[cfg(target_os = "android")]
pub use installation::set_android_script_vm;
pub use installation::{JSC_LIBRARIES, development_resource, distribution_root};
#[cfg(not(target_os = "ios"))]
pub use kit::{archive_game, create_runtime_kit};
pub use kit::{check_kit, published_kit_version};
pub use manifest::{BuildSettings, BuildTarget, Distribution, Project, ScriptVm};
pub use scaffold::{ModOptions, create_mod, create_project, default_core};
pub use whatever_platform::paths::{display_path, portable_path};

#[cfg(not(target_os = "ios"))]
mod web;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::load_web_bundle;
#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
pub use web::write_web_bundle;
