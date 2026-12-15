use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub struct ExecutableBrand<'a> {
    pub name: &'a str,
    pub company: &'a str,
    pub version: &'a str,
}
#[cfg(all(windows, not(target_vendor = "uwp")))]
pub use crate::windows_branding::apply as brand_executable;
#[cfg(not(all(windows, not(target_vendor = "uwp"))))]
pub fn brand_executable(
    _: &ExecutableBrand,
    _: &Path,
    _: &image::DynamicImage,
) -> anyhow::Result<()> {
    Ok(())
}

pub fn background_command(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}
pub const SUPPORTS_XBOX_EXPORT: bool = cfg!(all(windows, not(target_vendor = "uwp")));
#[cfg(target_arch = "wasm32")]
pub fn null_file() -> std::io::Result<std::io::Sink> {
    Ok(std::io::sink())
}
#[cfg(not(target_arch = "wasm32"))]
pub fn null_file() -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(if cfg!(windows) { "NUL" } else { "/dev/null" })
}
pub fn binary_directory(root: &Path) -> PathBuf {
    if cfg!(target_os = "macos") && root.file_name().is_some_and(|name| name == "MacOS") {
        root.to_path_buf()
    } else {
        root.join("bin")
    }
}
