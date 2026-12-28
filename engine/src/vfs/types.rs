use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VfsPath {
    pub mod_id: String,
    pub path: String,
}

impl VfsPath {
    pub fn parse(s: &str) -> Option<Self> {
        let (mod_id, path) = s.split_once("://")?;
        Some(VfsPath {
            mod_id: mod_id.to_owned(),
            path: path.to_owned(),
        })
    }
    pub fn as_string(&self) -> String {
        format!("{}://{}", self.mod_id, self.path)
    }
}

#[derive(Debug, Error)]
#[allow(dead_code)]
pub enum VfsError {
    #[error("path not found: {0}")]
    NotFound(String),
    #[error("invalid VFS path: {0}")]
    InvalidPath(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub trait Vfs: Send + Sync {
    /// Resolved source files stay readable even when the renderer has a cooked view.
    fn cooking(&self) -> Option<&crate::cooking::Assets> {
        None
    }
    /// Immutable archives can identify content without decompressing the entry.
    fn fingerprint(&self, _path: &VfsPath) -> Option<[u8; 32]> {
        None
    }
    fn size(&self, _path: &VfsPath) -> Option<u64> {
        None
    }
    fn read(&self, path: &VfsPath) -> Result<Vec<u8>, VfsError>;
    fn exists(&self, path: &VfsPath) -> bool;
    fn list(&self, mod_id: &str, prefix: &str) -> Result<Vec<String>, VfsError>;
}

pub type VfsHandle = Arc<dyn Vfs>;
