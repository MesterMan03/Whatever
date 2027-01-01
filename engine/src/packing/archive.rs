use super::index::{self, CHUNK, Chunk, Entry, HEADER, MAX_INDEX, digest};
use super::{PackPassword, PasswordRequired, crypto::Cipher};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, write::DeflateEncoder};
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
#[cfg(target_os = "ios")]
use whatever_script_vm::apple_hash::Sha256;

pub struct Archive {
    file: Mutex<File>,
    cipher: Option<Cipher>,
    pub entries: Vec<Entry>,
    pub index_digest: String,
}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct InputFile {
    pub owner: String,
    pub name: String,
    pub source: PathBuf,
    pub compress: bool,
}
impl Entry {
    pub(super) fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        for chunk in &self.chunks {
            hash.update(chunk.sha256.as_bytes());
        }
        hash.finalize().into()
    }

    pub fn deflated_chunks(&self) -> usize {
        self.chunks.iter().filter(|c| c.deflated).count()
    }
}
pub(super) fn write(
    path: &Path,
    files: &[InputFile],
    password: Option<&PackPassword>,
) -> Result<String> {
    let protected = password.map(Cipher::fresh).transpose()?;
    let mut output = File::create_new(path)?;
    output.write_all(&[0; HEADER])?;
    let mut entries = Vec::new();
    let mut raw = vec![0; CHUNK];
    for InputFile {
        owner,
        name,
        source,
        compress,
    } in files
    {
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
            let compressed = if *compress {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
                enc.write_all(data)?;
                let encoded = enc.finish()?;
                (encoded.len() < count).then_some(encoded)
            } else {
                None
            };
            let deflated = compressed.is_some();
            let stored = compressed.as_deref().unwrap_or(data);
            entry.chunks.push(Chunk {
                offset: output.stream_position()?,
                raw: count as u32,
                stored: stored.len() as u32,
                deflated,
                sha256: digest(data),
            });
            if let Some((cipher, _)) = &protected {
                let mut bytes = stored.to_vec();
                cipher.seal(output.stream_position()?, b"WPAK2 chunk", &mut bytes)?;
                output.write_all(&bytes)?;
            } else {
                output.write_all(stored)?;
            }
            size -= count as u64;
        }
        ensure!(
            input.read(&mut raw[..1])? == 0,
            "file grew during packing: {name}"
        );
        entries.push(entry);
    }
    let at = output.stream_position()?;
    let mut index = serde_json::to_vec(&entries)?;
    ensure!(index.len() as u64 <= MAX_INDEX, "WPAK index exceeds 32 MiB");
    let mut h = [0; HEADER];
    h[..4].copy_from_slice(b"WPAK");
    h[4] = if protected.is_some() { 2 } else { 1 };
    h[8..16].copy_from_slice(&at.to_le_bytes());
    let index_len = index.len() as u64 + if protected.is_some() { 16 } else { 0 };
    h[16..24].copy_from_slice(&index_len.to_le_bytes());
    if let Some((cipher, salt)) = &protected {
        h[24..40].copy_from_slice(salt);
        cipher.seal(u64::MAX, &h, &mut index)?;
    } else {
        h[24..56].copy_from_slice(&Sha256::digest(&index));
    }
    output.write_all(&index)?;
    output.rewind()?;
    output.write_all(&h)?;
    output.flush()?;
    Ok(digest(&index))
}
impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        Self::unlock(path, None)
    }
    pub fn encrypted(&self) -> bool {
        self.cipher.is_some()
    }
    pub fn unlock(path: &Path, password: Option<&PackPassword>) -> Result<Self> {
        Self::read_index(
            File::open(path).with_context(|| format!("open {}", path.display()))?,
            password,
            path.extension().is_some_and(|ext| ext == "wmod"),
        )
        .with_context(|| format!("invalid WPAK {}", path.display()))
    }
    fn read_index(mut file: File, password: Option<&PackPassword>, user_mod: bool) -> Result<Self> {
        let mut cipher = None;
        let (entries, index_digest) = index::read(&mut file, user_mod, usize::MAX, |h, data| {
            let key = Cipher::derive(password.ok_or(PasswordRequired)?, &h[24..40])?;
            key.open(u64::MAX, h, data)?;
            cipher = Some(key);
            Ok(())
        })?;
        Ok(Self {
            file: Mutex::new(file),
            entries,
            index_digest,
            cipher,
        })
    }
    pub fn copy_entry(&self, index: usize, out: &mut impl Write) -> Result<()> {
        let e = self
            .entries
            .get(index)
            .context("invalid WPAK entry number")?;
        e.copy_to(out, |c| {
            let mut data = vec![0; c.stored as usize + if self.encrypted() { 16 } else { 0 }];
            {
                let mut f = self
                    .file
                    .lock()
                    .map_err(|_| anyhow::anyhow!("WPAK reader unavailable"))?;
                f.seek(SeekFrom::Start(c.offset))?;
                f.read_exact(&mut data)?;
            }
            if let Some(cipher) = &self.cipher {
                cipher.open(c.offset, b"WPAK2 chunk", &mut data)?;
            }
            Ok(data)
        })
    }
    pub fn verify(&self) -> Result<()> {
        for i in 0..self.entries.len() {
            self.copy_entry(i, &mut std::io::sink())?;
        }
        Ok(())
    }
}
