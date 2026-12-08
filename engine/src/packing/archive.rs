use anyhow::{Context, Result, ensure};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const HEADER: usize = 64;
const CHUNK: usize = 256 * 1024;
const MAX_INDEX: u64 = 32 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Chunk {
    offset: u64,
    stored: u32,
    raw: u32,
    deflated: bool,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub owner: String,
    pub path: String,
    pub size: u64,
    chunks: Vec<Chunk>,
}
pub struct Archive {
    file: Mutex<File>,
    pub entries: Vec<Entry>,
    pub index_digest: String,
}
pub type InputFile = (String, String, PathBuf);
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn write(path: &Path, files: &[InputFile]) -> Result<String> {
    let mut output = File::create_new(path)?;
    output.write_all(&[0; HEADER])?;
    let mut entries = Vec::new();
    let mut raw = vec![0; CHUNK];
    for (owner, name, source) in files {
        let mut input = File::open(source)?;
        let mut size = input.metadata()?.len();
        let mut entry = Entry {
            owner: owner.clone(),
            path: name.clone(),
            size,
            chunks: vec![],
        };
        while size > 0 {
            let count = size.min(CHUNK as u64) as usize;
            let data = &mut raw[..count];
            input.read_exact(data)?;
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(data)?;
            let compressed = enc.finish()?;
            let deflated = compressed.len() < count;
            let stored: &[u8] = if deflated {
                compressed.as_slice()
            } else {
                data
            };
            entry.chunks.push(Chunk {
                offset: output.stream_position()?,
                raw: count as u32,
                stored: stored.len() as u32,
                deflated,
                sha256: digest(data),
            });
            output.write_all(stored)?;
            size -= count as u64;
        }
        ensure!(
            input.read(&mut raw[..1])? == 0,
            "file grew during packing: {name}"
        );
        entries.push(entry);
    }
    let at = output.stream_position()?;
    let index = serde_json::to_vec(&entries)?;
    ensure!(index.len() as u64 <= MAX_INDEX, "WPAK index exceeds 32 MiB");
    output.write_all(&index)?;
    let hash = Sha256::digest(&index);
    let mut h = [0; HEADER];
    h[..4].copy_from_slice(b"WPAK");
    h[4] = 1;
    h[8..16].copy_from_slice(&at.to_le_bytes());
    h[16..24].copy_from_slice(&(index.len() as u64).to_le_bytes());
    h[24..56].copy_from_slice(&hash);
    output.rewind()?;
    output.write_all(&h)?;
    output.flush()?;
    Ok(format!("{hash:x}"))
}
impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        Self::read_index(File::open(path).with_context(|| format!("open {}", path.display()))?)
            .with_context(|| format!("invalid WPAK {}", path.display()))
    }
    fn read_index(mut file: File) -> Result<Self> {
        let mut h = [0; HEADER];
        file.read_exact(&mut h)?;
        ensure!(
            &h[..4] == b"WPAK" && h[4..8] == [1, 0, 0, 0] && h[56..] == [0; 8],
            "unsupported WPAK version or flags"
        );
        let at = u64::from_le_bytes(h[8..16].try_into()?);
        let len = u64::from_le_bytes(h[16..24].try_into()?);
        ensure!(
            at >= HEADER as u64
                && len <= MAX_INDEX
                && at.checked_add(len) == Some(file.metadata()?.len()),
            "invalid WPAK index extent"
        );
        file.seek(SeekFrom::Start(at))?;
        let mut data = vec![0; len as usize];
        file.read_exact(&mut data)?;
        ensure!(
            Sha256::digest(&data)[..] == h[24..56],
            "WPAK index checksum mismatch"
        );
        let entries: Vec<Entry> = serde_json::from_slice(&data)?;
        let mut offset = HEADER as u64;
        let mut names = super::paths::Names::default();
        for entry in &entries {
            super::paths::pack_name(&entry.owner)?;
            super::paths::portable(&entry.path)?;
            ensure!(
                !super::routing::bootstrap(&entry.owner, &entry.path),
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
                    .checked_add(c.stored.into())
                    .context("chunk extent overflow")?;
                size = size
                    .checked_add(c.raw.into())
                    .context("entry size overflow")?;
            }
            ensure!(size == entry.size, "invalid size for {}", entry.path);
        }
        ensure!(offset == at, "unexpected gap or overlap in WPAK payload");
        Ok(Self {
            file: Mutex::new(file),
            entries,
            index_digest: digest(&data),
        })
    }
    pub fn copy_entry(&self, index: usize, out: &mut impl Write) -> Result<()> {
        let e = self
            .entries
            .get(index)
            .context("invalid WPAK entry number")?;
        for c in &e.chunks {
            let mut data = vec![0; c.stored as usize];
            {
                let mut f = self
                    .file
                    .lock()
                    .map_err(|_| anyhow::anyhow!("WPAK reader unavailable"))?;
                f.seek(SeekFrom::Start(c.offset))?;
                f.read_exact(&mut data)?;
            }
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
                e.owner,
                e.path
            );
            out.write_all(&raw)?;
        }
        Ok(())
    }
    pub fn verify(&self) -> Result<()> {
        for i in 0..self.entries.len() {
            self.copy_entry(i, &mut std::io::sink())?;
        }
        Ok(())
    }
}
