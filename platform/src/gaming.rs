//! Native providers. The engine resolves project keys before crossing this boundary.
mod protocol;
pub use protocol::{Op, Reply};

#[cfg(any(test, target_os = "ios", target_os = "macos"))]
mod game_center;
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub use game_center::GameCenter;

#[cfg(any(
    target_os = "macos",
    all(
        target_arch = "x86_64",
        not(target_vendor = "uwp"),
        any(windows, target_os = "linux")
    )
))]
mod steam;
#[cfg(any(
    target_os = "macos",
    all(
        target_arch = "x86_64",
        not(target_vendor = "uwp"),
        any(windows, target_os = "linux")
    )
))]
pub use steam::Steam;

pub trait Provider: Send {
    fn call(&mut self, op: Op, id: &str, value: i64) -> Reply;
}

pub fn steam_files(os: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match os {
        "windows" => Some(("whatever_steam.dll", "win64", "steam_api64.dll")),
        "macos" => Some(("libwhatever_steam.dylib", "osx", "libsteam_api.dylib")),
        "linux" => Some(("libwhatever_steam.so", "linux64", "libsteam_api.so")),
        _ => None,
    }
}
