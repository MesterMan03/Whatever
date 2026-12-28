//! Immutable, disposable build products. A key describes the recipe and inputs,
//! never a path that a mod can choose on the host filesystem.
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, Result, ensure};
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};
#[cfg(target_os = "ios")]
use whatever_script_vm::apple_hash::Sha256;

const MAGIC: &[u8; 8] = b"WCOOK001";
const LIMIT: usize = 256 << 20;
const HEADER: usize = 8 + 32 + 32;
pub(super) const DEFAULT_BUDGET: u64 = 2 << 30;

pub(crate) trait Artifact: Sized {
    /// Returning None keeps unsupported variants (e.g. oversized streams) transient.
    fn encode(&self) -> Result<Option<Vec<u8>>>;
    fn decode(data: &[u8]) -> Result<Self>;
}

pub(crate) struct Source {
    pub id: [u8; 32],
    path: VfsPath,
    bytes: Option<Vec<u8>>,
}

impl Source {
    pub fn open(vfs: &dyn Vfs, uri: &str) -> Result<Self> {
        let path = VfsPath::parse(uri).context("expected mod://asset")?;
        ensure!(
            vfs.size(&path).is_none_or(|s| s <= LIMIT as u64),
            "{uri} exceeds the source size limit"
        );
        if let Some(id) = vfs.fingerprint(&path) {
            return Ok(Self {
                id,
                path,
                bytes: None,
            });
        }
        let bytes = vfs.read(&path).with_context(|| format!("read {uri}"))?;
        ensure!(bytes.len() <= LIMIT, "{uri} exceeds the source size limit");
        // Use the same sequence of uncompressed chunk digests as packed exports.
        let mut hash = Sha256::new();
        for part in bytes.chunks(256 * 1024) {
            hash.update(format!("{:x}", Sha256::digest(part)).as_bytes());
        }
        Ok(Self {
            id: hash.finalize().into(),
            path,
            bytes: Some(bytes),
        })
    }

    pub(crate) fn buffered_len(&self) -> usize {
        self.bytes.as_ref().map_or(0, Vec::len)
    }

    pub fn read(self, vfs: &dyn Vfs) -> Result<Vec<u8>> {
        match self.bytes {
            Some(data) => Ok(data),
            None => Ok(vfs.read(&self.path)?),
        }
    }
}

#[derive(Default)]
pub(crate) struct Store {
    pub(super) root: Option<PathBuf>,
    pub(super) shipped: Option<PathBuf>,
    pub(super) strict: bool,
    pub(super) explain: bool,
    pub(super) events: Mutex<Vec<String>>,
    pub(super) hits: AtomicUsize,
    pub(super) misses: AtomicUsize,
    pub(super) repaired: AtomicUsize,
    pub(super) transient: AtomicUsize,
    pub(super) written: AtomicUsize,
    // Coalesce parallel consumers without holding a global lock across imports.
    locks: [Mutex<()>; 32],
    atlas_lock: Mutex<()>,
}

fn object_path(root: &Path, key: &str) -> PathBuf {
    root.join(format!("{key}.wcook"))
}

fn read_object<T: Artifact>(path: &Path, key: &[u8; 32]) -> Result<Option<T>> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        info.is_file() && info.len() <= (HEADER + LIMIT) as u64,
        "invalid cooked object size"
    );
    let mut file = File::open(path)?;
    let mut header = [0; HEADER];
    file.read_exact(&mut header)?;
    ensure!(
        &header[..8] == MAGIC && &header[8..40] == key,
        "invalid cooked object header"
    );
    let mut data = Vec::new();
    data.try_reserve_exact((info.len() as usize).saturating_sub(HEADER))?;
    file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() <= LIMIT && Sha256::digest(&data)[..] == header[40..],
        "invalid cooked object checksum"
    );
    T::decode(&data).map(Some)
}

fn publish(path: &Path, key: &[u8; 32], bytes: &[u8]) -> Result<()> {
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    let temporary = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Relaxed)
    ));
    let mut file = File::create_new(&temporary)?;
    let result = (|| -> Result<()> {
        file.write_all(MAGIC)?;
        file.write_all(key)?;
        file.write_all(&Sha256::digest(bytes))?;
        file.write_all(bytes)?;
        file.flush()?;
        drop(file);
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

impl Store {
    fn event(&self, action: &str, name: &str, key: &str) {
        if self.explain
            && let Ok(mut events) = self.events.lock()
        {
            events.push(format!("{action:9} {}  {name}", &key[..16]));
        }
    }

    pub fn get<T: Artifact>(
        &self,
        name: &str,
        kind: &str,
        settings: impl serde::Serialize,
        inputs: &[[u8; 32]],
        make: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if self.root.is_none() && self.shipped.is_none() {
            self.transient.fetch_add(1, Relaxed);
            return make();
        }
        let mut hash = Sha256::new();
        hash.update(MAGIC);
        hash.update(serde_json::to_vec(&(kind, settings))?);
        for id in inputs {
            hash.update(id);
        }
        let digest = hash.finalize();
        let key = format!("{digest:x}");
        let bytes: [u8; 32] = digest.into();
        let lock = if kind.starts_with("atlas-") || kind.starts_with("grid-") {
            &self.atlas_lock
        } else {
            &self.locks[bytes[0] as usize % self.locks.len()]
        };
        let _lock = lock.lock().ok();
        for (root, action) in [(&self.root, "hit"), (&self.shipped, "shipped")] {
            let Some(root) = root else { continue };
            let path = object_path(root, &key);
            match read_object(&path, &bytes) {
                Ok(Some(item)) => {
                    self.hits.fetch_add(1, Relaxed);
                    self.event(action, name, &key);
                    return Ok(item);
                }
                Ok(None) => (),
                Err(error) => {
                    tracing::warn!(%name,%error,"ignoring invalid cooked asset");
                    self.repaired.fetch_add(1, Relaxed);
                }
            }
        }
        let item = make()?;
        self.misses.fetch_add(1, Relaxed);
        if let Some(root) = &self.root
            && let Some(data) = item.encode()?
            && data.len() <= LIMIT
        {
            let path = object_path(root, &key);
            if let Err(error) = publish(&path, &bytes, &data) {
                if self.strict {
                    return Err(error).with_context(|| format!("publish {}", path.display()));
                }
                tracing::warn!(%error,"asset cache unavailable, using memory");
            } else {
                if self.strict {
                    read_object::<T>(&path, &bytes)?.context("missing just-written asset")?;
                }
                self.written.fetch_add(data.len() + HEADER, Relaxed);
                self.event("cooked", name, &key);
                return Ok(item);
            }
        }
        self.event("transient", name, &key);
        self.transient.fetch_add(1, Relaxed);
        Ok(item)
    }

    /// Only our own regular object files are candidates, never source files, in-flight
    /// writes, directories, or links. An evicted product can always be rebuilt.
    pub(super) fn trim(&self, budget: u64) -> Result<usize> {
        let Some(root) = &self.root else { return Ok(0) };
        let mut files = Vec::new();
        let mut size = 0u64;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name();
            if !name
                .to_str()
                .and_then(|s| s.strip_suffix(".wcook"))
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                || !entry.file_type()?.is_file()
            {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                size = size.saturating_add(meta.len());
                files.push((meta.modified().ok(), entry.path(), meta.len()));
            }
        }
        if size <= budget {
            return Ok(0);
        }
        files.sort_unstable();
        let mut removed = 0;
        for (_, path, n) in files {
            if size <= budget {
                break;
            }
            if fs::remove_file(path).is_ok() {
                size = size.saturating_sub(n);
                removed += 1;
            }
        }
        Ok(removed)
    }
}
