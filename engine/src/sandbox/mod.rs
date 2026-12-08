mod atomic;
mod paths;
pub(crate) use atomic::atomic_write;
pub(crate) use paths::resolved_path;
pub use paths::{resolve_contained, valid_storage_id};
