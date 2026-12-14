//! The Xbox kit stages this module in its private wgpu-hal copy. A match
//! requires the exact HLSL emitted after applying bindings and overrides,
//! not just the WGSL asset name. Never load driver-specific PSO data here.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, vec::Vec};

pub const FILE: &str = "xbox-fxc.bin";
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
const MAGIC: &[u8; 8] = b"WFXC\0\0\0\x01";
pub type Key = [u8; 32];
pub type Shaders = BTreeMap<Key, Vec<u8>>;

pub fn key(hlsl: &str, entry: &str, profile: &str, flags: u32) -> Key {
    let mut hash = Sha256::new();
    hash.update(MAGIC);
    hash.update(flags.to_le_bytes());
    for part in [entry, profile, hlsl] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hash.finalize().into()
}

fn valid(blob: &[u8]) -> bool {
    blob.len() >= 32
        && blob.starts_with(b"DXBC")
        && blob[24..28] == (blob.len() as u32).to_le_bytes()
}

#[cfg(not(target_vendor = "uwp"))]
pub fn encode(items: &Shaders) -> Option<Vec<u8>> {
    if items.len() > MAX_ENTRIES {
        return None;
    }
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for (key, blob) in items {
        if blob.len() > MAX_BYTES || bytes.len() + 36 + blob.len() + 32 > MAX_BYTES || !valid(blob)
        {
            return None;
        }
        bytes.extend_from_slice(key);
        bytes.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        bytes.extend_from_slice(blob);
    }
    bytes.extend_from_slice(&Sha256::digest(&bytes));
    Some(bytes)
}

#[cfg(any(test, target_vendor = "uwp"))]
pub fn decode(bytes: &[u8]) -> Option<Shaders> {
    fn take<const N: usize>(data: &mut &[u8]) -> Option<[u8; N]> {
        data.split_off(..N)?.try_into().ok()
    }
    if !(44..=MAX_BYTES).contains(&bytes.len()) {
        return None;
    }
    let (body, digest) = bytes.split_at(bytes.len() - 32);
    if Sha256::digest(body)[..] != *digest {
        return None;
    }
    let mut tail = body.strip_prefix(MAGIC)?;
    let count = u32::from_le_bytes(take(&mut tail)?) as usize;
    if count > MAX_ENTRIES {
        return None;
    }
    let mut items = Shaders::new();
    for _ in 0..count {
        let id = take::<32>(&mut tail)?;
        let size = u32::from_le_bytes(take(&mut tail)?) as usize;
        let blob = tail.split_off(..size)?;
        if !valid(blob) || items.insert(id, blob.to_vec()).is_some() {
            return None;
        }
    }
    tail.is_empty().then_some(items)
}

#[cfg(all(test, not(target_vendor = "uwp")))]
mod tests {
    use super::*;
    #[test]
    fn exact_program_only() {
        let expected = key("shader", "vs", "vs_5_1", 1);
        for other in [
            key("shader2", "vs", "vs_5_1", 1),
            key("shader", "vs2", "vs_5_1", 1),
            key("shader", "vs", "ps_5_1", 1),
            key("shader", "vs", "vs_5_1", 0),
        ] {
            assert_ne!(expected, other);
        }
    }

    #[test]
    fn reject_corrupt_or_partial_archives() -> anyhow::Result<()> {
        let mut blob = vec![0; 32];
        blob[..4].copy_from_slice(b"DXBC");
        blob[24] = 32;
        let items = Shaders::from([([4; 32], blob)]);
        let mut bytes =
            encode(&items).ok_or_else(|| anyhow::anyhow!("could not encode fixture"))?;
        assert_eq!(decode(&bytes).as_ref(), Some(&items));
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_none());
        }
        bytes[19] ^= 1;
        assert!(decode(&bytes).is_none());
        bytes[44..48].fill(255);
        let last = bytes.len() - 32;
        let digest = Sha256::digest(&bytes[..last]);
        bytes[last..].copy_from_slice(&digest);
        assert!(decode(&bytes).is_none());
        Ok(())
    }
}
