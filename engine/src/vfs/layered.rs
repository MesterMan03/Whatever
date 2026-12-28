use super::{Vfs, VfsError, VfsPath};
use crate::debug::{DebugSwitches, SharedDebugSwitches};
use crate::logging::SharedLogWriter;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::{Arc, Mutex};

pub struct LayeredVfs {
    pub(crate) cooking: Option<crate::cooking::Assets>,
    modified: HashMap<String, Vec<u8>>,
    layers: Vec<Box<dyn Vfs>>,
    overrides: HashMap<String, VfsPath>,
    override_dests: HashSet<String>,
    log_writer: Option<SharedLogWriter>,
    log_console: Arc<Mutex<Vec<String>>>,
    switches: SharedDebugSwitches,
}

impl LayeredVfs {
    pub fn new() -> Self {
        LayeredVfs {
            cooking: None,
            modified: HashMap::new(),
            layers: Vec::new(),
            overrides: HashMap::new(),
            override_dests: HashSet::new(),
            log_writer: None,
            log_console: Arc::new(Mutex::new(Vec::new())),
            switches: Arc::new(DebugSwitches::new(false, false, false, false, false)),
        }
    }

    pub fn set_log(
        &mut self,
        writer: SharedLogWriter,
        console: Arc<Mutex<Vec<String>>>,
        switches: SharedDebugSwitches,
    ) {
        self.log_writer = Some(writer);
        self.log_console = console;
        self.switches = switches;
    }

    pub fn push_layer(&mut self, layer: Box<dyn Vfs>) {
        self.layers.push(layer);
    }

    pub(crate) fn has_file(&self, path: &VfsPath) -> bool {
        self.layers.iter().any(|layer| layer.exists(path))
    }

    pub(crate) fn set_modified(&mut self, path: String, bytes: Vec<u8>) {
        self.modified.insert(path, bytes);
    }
    pub fn add_override(&mut self, from: VfsPath, to: VfsPath) {
        self.vfs_log(&format!(
            "override: {} -> {}",
            from.as_string(),
            to.as_string()
        ));
        self.modified.remove(&from.as_string());
        self.override_dests.insert(to.as_string());
        self.overrides.insert(from.as_string(), to);
    }

    fn source<'a>(&'a self, path: &'a VfsPath) -> Option<(&'a dyn Vfs, &'a VfsPath)> {
        let key = path.as_string();
        if self.override_dests.contains(&key) || self.modified.contains_key(&key) {
            return None;
        }
        let resolved = self.overrides.get(&key).unwrap_or(path);
        let layer = self
            .layers
            .iter()
            .rev()
            .find(|layer| layer.exists(resolved))?;
        Some((layer.as_ref(), resolved))
    }

    fn vfs_log(&self, msg: &str) {
        if !self.switches.vfs() {
            return;
        }
        let now = chrono::Local::now().format("%H:%M:%S%.3f");
        if let Some(ref w) = self.log_writer
            && let Ok(mut writer) = w.lock()
        {
            let _ = writeln!(writer, "[{now}] [vfs] {msg}");
            let _ = writer.flush();
        }
        if let Ok(mut v) = self.log_console.lock() {
            v.push(format!("[{now}] [vfs] {msg}"));
        }
    }
}

impl Vfs for LayeredVfs {
    fn cooking(&self) -> Option<&crate::cooking::Assets> {
        self.cooking.as_ref()
    }

    fn fingerprint(&self, path: &VfsPath) -> Option<[u8; 32]> {
        let (layer, resolved) = self.source(path)?;
        layer.fingerprint(resolved)
    }

    fn size(&self, path: &VfsPath) -> Option<u64> {
        if let Some(data) = self.modified.get(&path.as_string()) {
            return Some(data.len() as u64);
        }
        let (layer, resolved) = self.source(path)?;
        layer.size(resolved)
    }

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>, VfsError> {
        if self.override_dests.contains(&path.as_string()) {
            self.vfs_log(&format!(
                "read {} -> blocked (override destination)",
                path.as_string()
            ));
            return Err(VfsError::NotFound(path.as_string()));
        }
        if let Some(data) = self.modified.get(&path.as_string()) {
            return Ok(data.clone());
        }
        let resolved = self.overrides.get(&path.as_string()).unwrap_or(path);
        for layer in self.layers.iter().rev() {
            if layer.exists(resolved) {
                let result = layer.read(resolved);
                match &result {
                    Ok(bytes) => {
                        if resolved.as_string() != path.as_string() {
                            self.vfs_log(&format!(
                                "read {} -> ok ({} bytes, redirected: {})",
                                path.as_string(),
                                bytes.len(),
                                resolved.as_string()
                            ));
                        } else {
                            self.vfs_log(&format!(
                                "read {} -> ok ({} bytes)",
                                path.as_string(),
                                bytes.len()
                            ));
                        }
                    }
                    Err(e) => self.vfs_log(&format!("read {} -> err: {e}", path.as_string())),
                }
                return result;
            }
        }
        self.vfs_log(&format!("read {} -> not found", path.as_string()));
        Err(VfsError::NotFound(path.as_string()))
    }

    fn exists(&self, path: &VfsPath) -> bool {
        if self.override_dests.contains(&path.as_string()) {
            self.vfs_log(&format!(
                "exists {} -> false (override destination)",
                path.as_string()
            ));
            return false;
        }
        let resolved = self.overrides.get(&path.as_string()).unwrap_or(path);
        let found = self.layers.iter().any(|l| l.exists(resolved));
        if resolved.as_string() != path.as_string() {
            self.vfs_log(&format!(
                "exists {} -> {found} (redirected: {})",
                path.as_string(),
                resolved.as_string()
            ));
        } else {
            self.vfs_log(&format!("exists {} -> {found}", path.as_string()));
        }
        found
    }

    fn list(&self, mod_id: &str, prefix: &str) -> Result<Vec<String>, VfsError> {
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        let mut suppressed = 0usize;
        for layer in self.layers.iter().rev() {
            for entry in layer.list(mod_id, prefix)? {
                let full = format!("{mod_id}://{entry}");
                if self.override_dests.contains(&full) {
                    suppressed += 1;
                    continue;
                }
                if seen.insert(entry.clone()) {
                    results.push(entry);
                }
            }
        }
        let prefix_display = if prefix.is_empty() {
            String::new()
        } else {
            format!("{prefix}/")
        };
        if suppressed > 0 {
            self.vfs_log(&format!(
                "list {mod_id}://{prefix_display} -> {} entries ({suppressed} suppressed as override destinations)",
                results.len()
            ));
        } else {
            self.vfs_log(&format!(
                "list {mod_id}://{prefix_display} -> {} entries",
                results.len()
            ));
        }
        Ok(results)
    }
}

impl Default for LayeredVfs {
    fn default() -> Self {
        Self::new()
    }
}
