#[cfg(target_os = "ios")]
pub mod apple_hash;
#[cfg(target_os = "ios")]
mod ios_engine;
#[cfg(all(target_vendor = "uwp", feature = "xbox-player"))]
mod linked_guest;
mod runtime;
mod source_cache;
pub use source_cache::SourceCacheKey;

pub use runtime::{
    EmbeddedLimits, EmbeddedRuntime, HostReply, HostRequest, MixinTarget, SimulationRuntime,
    valid_mod_id,
};

#[cfg(test)]
mod tests;
