//! Private player extension. Only this library links Valve's redistributable.
#![cfg(any(
    target_os = "macos",
    all(
        target_arch = "x86_64",
        not(target_vendor = "uwp"),
        any(windows, target_os = "linux")
    )
))]

mod client;
#[path = "../../src/gaming/protocol.rs"]
#[allow(dead_code)] // Discriminants are also constructed in the host and on iOS.
mod protocol;
