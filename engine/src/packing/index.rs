//! The runtime and the standalone Explorer DLL share the same index reader.
//! Only the runtime supplies a decryptor. Both verify chunks before writing them.
use anyhow::{Context, Result, ensure};
use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};
#[cfg(target_os = "ios")]
use whatever_script_vm::apple_hash::Sha256;

pub(super) const HEADER: usize = 64;
pub(super) const CHUNK: usize = 256 * 1024;
pub(super) const MAX_INDEX: u64 = 32 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chunk {
    pub(super) offset: u64,
    pub(super) stored: u32,
    pub(super) raw: u32,
    pub(super) deflated: bool,
    pub(super) sha256: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub owner: String,
    pub path: String,
    pub size: u64,
    pub(super) chunks: Vec<Chunk>,
}

impl Entry {
    pub(super) fn copy_to(
        &self,
        out: &mut impl Write,
        mut read: impl FnMut(&Chunk) -> Result<Vec<u8>>,
    ) -> Result<()> {
        for c in &self.chunks {
            let data = read(c)?;
            out.write_all(&self.decode(c, data)?)?;
        }
        Ok(())
    }

    pub(super) fn decode(&self, c: &Chunk, data: Vec<u8>) -> Result<Vec<u8>> {
        let raw = if c.deflated {
            let mut buf = Vec::with_capacity(c.raw as usize);
            let mut decoder = DeflateDecoder::new(data.as_slice());
            (&mut decoder)
                .take(c.raw as u64 + 1)
                .read_to_end(&mut buf)?;
            ensure!(
                decoder.total_in() == u64::from(c.stored),
                "invalid compressed extent"
            );
            buf
        } else {
            data
        };
        ensure!(
            raw.len() == c.raw as usize && digest(&raw) == c.sha256,
            "bad chunk for {}/{}",
            self.owner,
            self.path
        );
        Ok(raw)
    }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn read(
    file: &mut File,
    user_mod: bool,
    name_budget: usize,
    decrypt: impl FnOnce(&[u8; HEADER], &mut Vec<u8>) -> Result<()>,
) -> Result<(Vec<Entry>, String)> {
    let mut h = [0; HEADER];
    file.read_exact(&mut h)?;
    let protected = h[4..8] == [2, 0, 0, 0];
    #[cfg(target_os = "ios")]
    ensure!(!protected, "iPhone builds require plain WPAK files");
    ensure!(
        &h[..4] == b"WPAK"
            && ((protected && h[40..] == [0; 24])
                || (h[4..8] == [1, 0, 0, 0] && h[56..] == [0; 8])),
        "unsupported WPAK version or flags"
    );
    let at = u64::from_le_bytes(h[8..16].try_into()?);
    let len = u64::from_le_bytes(h[16..24].try_into()?);
    ensure!(
        at >= HEADER as u64
            && len <= MAX_INDEX + if protected { 16 } else { 0 }
            && at.checked_add(len) == Some(file.metadata()?.len()),
        "invalid WPAK index extent"
    );
    file.seek(SeekFrom::Start(at))?;
    let mut data = vec![0; len as usize];
    file.read_exact(&mut data)?;
    let index_digest = digest(&data);
    if protected {
        decrypt(&h, &mut data)?;
    } else {
        ensure!(
            Sha256::digest(&data)[..] == h[24..56],
            "WPAK index checksum mismatch"
        );
    }
    let entries: Vec<Entry> = serde_json::from_slice(&data)?;
    let mut offset = HEADER as u64;
    let mut names = Names {
        remaining: name_budget,
        ..Names::default()
    };
    for entry in &entries {
        pack_name(&entry.owner)?;
        portable(&entry.path)?;
        ensure!(
            !bootstrap(&entry.owner, &entry.path) || (user_mod && entry.path == "mod.toml"),
            "bootstrap file in archive"
        );
        names.add(&format!("{}/{}", entry.owner, entry.path))?;
        let mut size = 0u64;
        for c in &entry.chunks {
            ensure!(
                c.offset == offset
                    && c.raw > 0
                    && c.raw <= CHUNK as u32
                    && c.stored > 0
                    && c.stored <= c.raw
                    && (c.deflated || c.stored == c.raw)
                    && c.sha256.len() == 64
                    && c.sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "invalid WPAK chunk"
            );
            offset = offset
                .checked_add(u64::from(c.stored) + if protected { 16 } else { 0 })
                .context("chunk extent overflow")?;
            size = size
                .checked_add(c.raw.into())
                .context("entry size overflow")?;
        }
        ensure!(size == entry.size, "invalid size for {}", entry.path);
    }
    ensure!(offset == at, "unexpected gap or overlap in WPAK payload");
    Ok((entries, index_digest))
}

pub fn bootstrap(owner: &str, path: &str) -> bool {
    path == "mod.toml" || (owner == "core" && path == "meta.toml")
}

pub(crate) fn portable(path: &str) -> Result<()> {
    ensure!(
        path.len() <= 4096 && path.split('/').count() <= 64,
        "pack path too long"
    );
    for part in path.split('/') {
        let base = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !part.chars().any(char::is_control)
                && !matches!(
                    base.as_str(),
                    "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
                )
                && !base
                    .strip_prefix("COM")
                    .or_else(|| base.strip_prefix("LPT"))
                    .is_some_and(|s| matches!(s, "¹" | "²" | "³")
                        || (s.len() == 1 && s.as_bytes()[0].is_ascii_digit())),
            "non-portable pack path '{path}'"
        );
    }
    Ok(())
}
pub(super) fn pack_name(name: &str) -> Result<()> {
    ensure!(
        name.len() <= 128
            && !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')),
        "invalid WPAK name '{name}'"
    );
    portable(name)
}
pub(super) struct Names {
    paths: std::collections::BTreeMap<String, (String, bool)>,
    remaining: usize,
}
impl Default for Names {
    fn default() -> Self {
        Self {
            paths: Default::default(),
            remaining: usize::MAX,
        }
    }
}
impl Names {
    pub fn add(&mut self, path: &str) -> Result<()> {
        for end in path.match_indices('/').map(|(i, _)| i).chain([path.len()]) {
            let part = &path[..end];
            let dir = end < path.len();
            match self.paths.entry(part.to_lowercase()) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    // Bound expansion of deep paths into many distinct directory prefixes
                    // in memory-constrained hosts. Charge for the strings and node overhead.
                    self.remaining = self
                        .remaining
                        .checked_sub(128 + part.len() + slot.key().len())
                        .context("archive directory tree too large")?;
                    slot.insert((part.into(), dir));
                }
                std::collections::btree_map::Entry::Occupied(slot) => ensure!(
                    dir && slot.get().1 && slot.get().0 == part,
                    "conflicting pack path '{part}'"
                ),
            }
        }
        Ok(())
    }
}
