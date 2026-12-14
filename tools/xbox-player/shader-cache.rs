//! Compiled only in the Xbox kit's private copy of wgpu-hal.
//! The caller supplies the installed package's Game directory. No mod,
//! writable storage, or VFS mount participates in this lookup.
use super::fxc_archive::{self as archive, Shaders};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    vec::Vec,
};

static SHADERS: OnceLock<Shaders> = OnceLock::new();
static HITS: AtomicUsize = AtomicUsize::new(0);
static MISSES: AtomicUsize = AtomicUsize::new(0);
static COMPUTE_MISSES: AtomicUsize = AtomicUsize::new(0);

fn read(root: &Path) -> Option<Shaders> {
    let file = File::open(root.join(archive::FILE)).ok()?;
    let mut bytes = Vec::new();
    file.take((archive::MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    archive::decode(&bytes)
}

pub fn install(root: &Path) -> usize {
    SHADERS.get_or_init(|| read(root).unwrap_or_default()).len()
}

pub fn counts() -> (usize, usize, usize) {
    (
        HITS.load(Relaxed),
        MISSES.load(Relaxed),
        COMPUTE_MISSES.load(Relaxed),
    )
}

pub(super) fn lookup(
    source: &str,
    entry: &str,
    profile: &str,
    flags: u32,
) -> Option<&'static [u8]> {
    let items = SHADERS.get()?;
    let hit = (!items.is_empty())
        .then(|| archive::key(source, entry, profile, flags))
        .and_then(|key| items.get(&key));
    if hit.is_some() {
        HITS.fetch_add(1, Relaxed);
    } else {
        MISSES.fetch_add(1, Relaxed);
        if profile.starts_with("cs_") {
            COMPUTE_MISSES.fetch_add(1, Relaxed);
        }
    }
    hit.map(Vec::as_slice)
}
