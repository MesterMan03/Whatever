#[cfg(all(target_vendor = "uwp", feature = "xbox-player"))]
mod linked_guest;
mod runtime;
mod source_cache;
pub use source_cache::SourceCacheKey;

#[cfg(all(target_vendor = "uwp", feature = "xbox-probe"))]
#[path = "../../tools/xbox-probe/vm.rs"]
mod xbox_probe;

pub use runtime::{
    EmbeddedLimits, EmbeddedRuntime, HostReply, HostRequest, SimulationRuntime, valid_mod_id,
};

#[cfg(test)]
mod tests;
