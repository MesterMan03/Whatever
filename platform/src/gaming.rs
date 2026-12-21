//! Native providers. The engine resolves project keys before crossing this boundary.
mod protocol;
pub mod socket_api;
/// Optional store networking. Operations are synchronous, connection and
/// matchmaking results arrive through the normal Steam callback pump.
pub trait StoreSockets: Send + Sync {
    fn call(&self, frame: &mut socket_api::Frame, data: &mut [u8]) -> i32;
}
pub type SocketPort = std::sync::Arc<dyn StoreSockets>;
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
    fn network(&self) -> Option<SocketPort> {
        None
    }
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
