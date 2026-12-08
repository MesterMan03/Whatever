mod atomic;
mod paths;
pub(crate) use atomic::atomic_write;
pub use paths::{resolve_contained, valid_storage_id};
