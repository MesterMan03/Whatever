use super::catalog::Files;
use crate::vfs::{Vfs, VfsError, VfsPath};
use std::sync::Arc;
pub(crate) struct PackedLayer {
    owner: String,
    files: Arc<Files>,
    physical: String,
    logical: String,
}
impl PackedLayer {
    pub(crate) fn new(owner: &str, files: Arc<Files>, physical: &str, logical: &str) -> Self {
        let prefix = |p: &str| {
            if p == "." || p.is_empty() {
                String::new()
            } else {
                format!("{}/", p.trim_end_matches('/'))
            }
        };
        Self {
            owner: owner.into(),
            files,
            physical: prefix(physical),
            logical: prefix(logical),
        }
    }
    fn key(&self, path: &VfsPath) -> Option<String> {
        if path.mod_id != self.owner {
            return None;
        }
        Some(format!(
            "{}{}",
            self.physical,
            path.path.strip_prefix(&self.logical)?
        ))
    }
}
impl Vfs for PackedLayer {
    fn fingerprint(&self, path: &VfsPath) -> Option<[u8; 32]> {
        let (archive, index) = self.files.entries().get(&self.key(path)?)?;
        Some(archive.entries[*index].fingerprint())
    }
    fn size(&self, path: &VfsPath) -> Option<u64> {
        self.files.size(&self.key(path)?)
    }

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>, VfsError> {
        let key = self
            .key(path)
            .filter(|k| self.files.size(k).is_some())
            .ok_or_else(|| VfsError::NotFound(path.as_string()))?;
        self.files
            .read(&key)
            .map_err(|e| VfsError::Io(std::io::Error::other(e)))
    }
    fn exists(&self, path: &VfsPath) -> bool {
        self.key(path)
            .is_some_and(|k| self.files.size(&k).is_some())
    }
    fn list(&self, owner: &str, prefix: &str) -> Result<Vec<String>, VfsError> {
        if self.owner != owner {
            return Ok(vec![]);
        }
        let prefix = prefix.trim_end_matches('/');
        let dir = format!("{prefix}/");
        Ok(self
            .files
            .paths()
            .filter_map(|p| p.strip_prefix(&self.physical))
            .map(|p| format!("{}{p}", self.logical))
            .filter(|p| prefix.is_empty() || p.starts_with(&dir))
            .collect())
    }
}
