//! Compile-time native services. Hosts create a presentation surface and drive the engine.
mod consent;
pub mod gamepad;
pub use consent::microphone_consent;
mod password;
pub mod paths;
mod services;
mod surface;
pub mod tooling;
#[cfg(all(windows, not(target_vendor = "uwp")))]
mod windows_branding;
pub use password::{PasswordCancelled, PromptWindow, prompt_password};
pub use services::Platform;
pub use surface::{PresentNotify, PresentationSurface};

#[cfg(all(windows, not(target_vendor = "uwp")))]
mod windows;
#[cfg(all(windows, not(target_vendor = "uwp")))]
pub use windows::Windows as NativePlatform;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Linux as NativePlatform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::MacOs as NativePlatform;
#[cfg(unix)]
mod unix;
#[cfg(target_vendor = "uwp")]
pub mod xbox;
#[cfg(target_vendor = "uwp")]
pub use xbox::Xbox as NativePlatform;

pub fn branded_launch() -> bool {
    cfg!(windows) && std::env::var_os("WHATEVER_DESKTOP_LAUNCH").is_some()
}
