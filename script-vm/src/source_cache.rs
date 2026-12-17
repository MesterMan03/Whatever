use crate::EmbeddedRuntime;
#[cfg(target_os = "ios")]
use crate::apple_hash::Sha256;
use anyhow::{Result, ensure};
use serde_json::Value;
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const MAX: u64 = 64 * 1024 * 1024;
const MAGIC: &[u8; 4] = b"WSC1";

/// A transform identity plus the exact mod, sources and linked SDKs.
#[derive(Clone, Copy)]
pub struct SourceCacheKey([u8; 32]);
impl SourceCacheKey {
    /// Local caches are private to the particular VM build running on this machine.
    pub fn new(owner: &str, files: &BTreeMap<String, String>) -> Self {
        static COMPILER: OnceLock<[u8; 32]> = OnceLock::new();
        let compiler =
            COMPILER.get_or_init(|| Sha256::digest(EmbeddedRuntime::bundled_bytes()).into());
        Self::from_sources(compiler, owner, files)
    }

    /// Exports cross build hosts. Both ends must use the script compiler inputs,
    /// not the native toolchain's representation of the embedded Wasm module.
    pub fn bundled(owner: &str, files: &BTreeMap<String, String>) -> Self {
        const COMPILER: &[u8; 32] = include_bytes!("../../runtime/dist/script-compiler.sha256");
        Self::from_sources(COMPILER, owner, files)
    }

    fn from_sources(compiler: &[u8; 32], owner: &str, files: &BTreeMap<String, String>) -> Self {
        // Keep the existing desktop key so upgrading does not evict working caches.
        let mut digest = Sha256::new();
        digest.update(compiler);
        digest.update(owner.as_bytes());
        for (name, text) in files {
            digest.update((name.len() as u64).to_le_bytes());
            digest.update(name.as_bytes());
            digest.update((text.len() as u64).to_le_bytes());
            digest.update(text.as_bytes());
        }
        Self(digest.finalize().into())
    }

    /// System.register and the QuickJS module loader consume different JS.
    /// Keep a distinct domain even if someone renames a bundled cache file.
    pub fn system_modules(&self) -> Self {
        let mut digest = Sha256::new();
        digest.update(b"Whatever/System.register/v1\0");
        digest.update(self.0);
        Self(digest.finalize().into())
    }

    pub fn android_system_modules(&self) -> Self {
        let mut digest = Sha256::new();
        digest.update(b"Whatever/System.register/android-es2019/v1\0");
        digest.update(self.0);
        Self(digest.finalize().into())
    }

    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Cache payloads contain portable JS source and metadata. No native code is loaded.
    pub fn read(&self, path: &Path) -> Option<Value> {
        let mut file = File::open(path).ok()?;
        let mut header = [0; 68];
        file.read_exact(&mut header).ok()?;
        if &header[..4] != MAGIC || header[4..36] != self.0 {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX || Sha256::digest(&bytes)[..] != header[36..] {
            return None;
        }
        let package: Value = serde_json::from_slice(&bytes).ok()?;
        (package["modules"]
            .as_object()?
            .values()
            .all(Value::is_string)
            && package["definitions"].is_array())
        .then_some(package)
    }

    pub fn write(&self, path: &Path, package: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(package)?;
        ensure!(bytes.len() as u64 <= MAX, "source cache exceeds size limit");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let (temp, file) = loop {
            let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let temp = path.with_extension(format!("{}.{}.tmp", std::process::id(), id));
            match OpenOptions::new().create_new(true).write(true).open(&temp) {
                Ok(file) => break (temp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        let result = (|| -> Result<()> {
            {
                // Close the temporary file before renaming on Windows.
                let mut file = file;
                file.write_all(MAGIC)?;
                file.write_all(&self.0)?;
                file.write_all(&Sha256::digest(&bytes))?;
                file.write_all(&bytes)?;
            }
            fs::rename(&temp, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_keys_use_the_portable_compiler_and_all_linked_sources() {
        let mut files = BTreeMap::from([
            ("entry.ts".into(), "import '@mods/core'".into()),
            (
                "__whatever_sdks__/core.ts".into(),
                "export const version = 1".into(),
            ),
        ]);
        let key = SourceCacheKey::bundled("demo", &files);
        let compiler = include_bytes!("../../runtime/dist/script-compiler.sha256");
        assert_eq!(
            key.0,
            SourceCacheKey::from_sources(compiler, "demo", &files).0
        );
        assert_ne!(key.0, SourceCacheKey::new("demo", &files).0);
        assert_ne!(key.0, SourceCacheKey::bundled("other", &files).0);
        assert_ne!(key.0, key.system_modules().0);
        assert_ne!(key.system_modules().0, key.android_system_modules().0);
        files.insert(
            "__whatever_sdks__/core.ts".into(),
            "export const version = 2".into(),
        );
        assert_ne!(key.0, SourceCacheKey::bundled("demo", &files).0);
    }

    #[test]
    fn validates_compiler_owner_sources_and_payload() -> Result<()> {
        let files = BTreeMap::from([("entry.ts".into(), "v1".into())]);
        let key = SourceCacheKey::from_sources(&[7; 32], "demo", &files);
        let dir =
            std::env::temp_dir().join(format!("whatever-source-cache-test-{}", std::process::id()));
        let path = dir.join("entry.wsc");
        let payload = serde_json::json!({"modules":{"entry.ts":"ok"},"definitions":[]});
        key.write(&path, &payload)?;
        assert_eq!(key.read(&path), Some(payload.clone()));
        for stale in [
            key.system_modules(),
            key.android_system_modules(),
            SourceCacheKey::from_sources(&[6; 32], "demo", &files),
            SourceCacheKey::from_sources(&[7; 32], "other", &files),
            SourceCacheKey::from_sources(
                &[7; 32],
                "demo",
                &BTreeMap::from([("entry.ts".into(), "v2".into())]),
            ),
            SourceCacheKey::from_sources(
                &[7; 32],
                "demo",
                &BTreeMap::from([("other.ts".into(), "v1".into())]),
            ),
        ] {
            assert!(stale.read(&path).is_none());
        }
        let mut file = OpenOptions::new().append(true).open(&path)?;
        file.write_all(b" ")?;
        drop(file);
        assert!(key.read(&path).is_none());
        key.write(&path, &payload)?;
        assert_eq!(key.read(&path), Some(payload));
        key.system_modules()
            .write(&path, &serde_json::json!({"modules":{},"definitions":[]}))?;
        assert!(key.read(&path).is_none());
        assert!(key.system_modules().read(&path).is_some());
        assert!(key.android_system_modules().read(&path).is_none());
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
