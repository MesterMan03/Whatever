//! Staged in wgpu-hal on desktop Windows. The VFS cannot supply bytecode.
//! Cache only the compiler output. The driver still creates every PSO.
use std::{
    env,
    ffi::c_void,
    format, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    string::String,
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
    vec::Vec,
};
const MAX: usize = 4 << 20;
const DIRECTORY: &str = "fxc-v1";
const TRACE: &str = "WHATEVER_TRACE_FXC";

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptHash(
        algorithm: *mut c_void,
        secret: *const u8,
        secret_size: u32,
        input: *const u8,
        len: u32,
        output: *mut u8,
        size: u32,
    ) -> i32;
}

// Windows 10's BCRYPT_SHA256_ALG_HANDLE pseudo handle needs no acquisition.
fn digest(data: &[u8]) -> Option<[u8; 32]> {
    let len = data.len().try_into().ok()?;
    let mut hash = [0; 32];
    // SAFETY: the synchronous call reads data and writes exactly 32 bytes.
    let status = unsafe {
        BCryptHash(
            65usize as *mut c_void,
            core::ptr::null(),
            0,
            data.as_ptr(),
            len,
            hash.as_mut_ptr(),
            32,
        )
    };
    (status == 0).then_some(hash)
}
pub(super) fn key(source: &str, entry: &str, profile: &str, flags: u32) -> Option<[u8; 32]> {
    let mut bytes = Vec::with_capacity(source.len() + 128);
    bytes.extend_from_slice(b"whatever-fxc-v1");
    bytes.extend_from_slice(&flags.to_le_bytes());
    for part in [entry, profile, source] {
        bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    digest(&bytes)
}
fn local() -> Option<PathBuf> {
    let base = PathBuf::from(env::var_os("LOCALAPPDATA")?);
    base.is_absolute()
        .then(|| base.join("Whatever").join(DIRECTORY))
}
fn name(key: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(69);
    for b in key {
        let _ = write!(text, "{b:02x}");
    }
    text.push_str(".dxbc");
    text
}
fn read(path: &Path, key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take((MAX + 65) as u64)
        .read_to_end(&mut data)
        .ok()?;
    if !(96..=MAX + 64).contains(&data.len()) || data[..32] != *key {
        return None;
    }
    let n = data.len() - 32;
    if digest(&data[..n])? != data[n..] {
        return None;
    }
    let blob = &data[32..n];
    if !blob.starts_with(b"DXBC") || blob[24..28] != (blob.len() as u32).to_le_bytes() {
        return None;
    }
    Some(blob.to_vec())
}
pub(super) fn lookup(key: &[u8; 32]) -> Option<Vec<u8>> {
    let file = name(key);
    let bundled = env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join(DIRECTORY)));
    for root in [bundled, local()].into_iter().flatten() {
        if let Some(bytes) = read(&root.join(&file), key) {
            if env::var_os(TRACE).is_some() {
                std::eprintln!("FXC hit {}", file);
            }
            return Some(bytes);
        }
    }
    None
}
fn prune(root: &Path) {
    let Ok(list) = fs::read_dir(root) else { return };
    let mut total = 0;
    let mut entries = Vec::new();
    for file in list.flatten() {
        let path = file.path();
        let Some(n) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".dxbc"))
        else {
            continue;
        };
        if n.len() != 64 || !n.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(m) = file.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        total += m.len();
        entries.push((m.modified().ok(), path, m.len()));
    }
    entries.sort_unstable_by_key(|e| e.0);
    for (_, path, size) in entries {
        if total <= 128 << 20 {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}
pub(super) fn store(key: &[u8; 32], blob: &[u8]) -> Option<()> {
    if blob.len() > MAX || !blob.starts_with(b"DXBC") {
        return None;
    }
    let root = local()?;
    fs::create_dir_all(&root).ok()?;
    static CLEAN: OnceLock<()> = OnceLock::new();
    CLEAN.get_or_init(|| prune(&root));
    let mut bytes = key.to_vec();
    bytes.extend_from_slice(blob);
    bytes.extend_from_slice(&digest(&bytes)?);
    let path = root.join(name(key));
    static ID: AtomicUsize = AtomicUsize::new(0);
    let tmp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = fs::File::create_new(&tmp).ok()?;
    let ok = f.write_all(&bytes).is_ok();
    drop(f);
    if !ok || fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    if env::var_os(TRACE).is_some() {
        std::eprintln!("FXC compiled {}", name(key));
    }
    Some(())
}
