//! Version 1 of the private, synchronous player ABI. Never pass Rust objects,
//! strings with embedded NULs, or allocator ownership across this boundary.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Init,
    Shutdown,
    Pump,
    Status,
    Achievement,
    Unlock,
    ShowAchievements,
    Submit,
    Submission,
    OverlayEnabled,
    SteamDeck,
    Friends,
    Community,
    Dashboard,
    AccessPoint,
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reply {
    Unavailable,
    Accepted,
    Loading,
    Ready,
    SignedOut,
    Locked,
    Pending,
    Unlocked,
    Failed,
    Idle,
    Submitted,
}
