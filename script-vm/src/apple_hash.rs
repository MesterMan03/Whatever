//! Incremental SHA-256 backed by CryptoKit in the signed iOS host.
use std::{ffi::c_void, fmt, io, ops::Deref, ptr::NonNull};

unsafe extern "C" {
    fn whatever_sha_new() -> *mut c_void;
    fn whatever_sha_update(ctx: *mut c_void, bytes: *const u8, count: usize);
    fn whatever_sha_finish(ctx: *mut c_void, out: *mut u8);
    fn whatever_sha_release(ctx: *mut c_void);
}

pub struct Sha256(NonNull<c_void>);
pub struct Hash([u8; 32]);

impl Sha256 {
    pub fn new() -> Self {
        // SAFETY: Swift returns a retained object owned only by this instance.
        Self(NonNull::new(unsafe { whatever_sha_new() }).expect("CryptoKit context"))
    }
    pub fn update(&mut self, data: impl AsRef<[u8]>) {
        let bytes = data.as_ref();
        if !bytes.is_empty() {
            // SAFETY: CryptoKit consumes this slice synchronously.
            unsafe { whatever_sha_update(self.0.as_ptr(), bytes.as_ptr(), bytes.len()) };
        }
    }
    pub fn finalize(self) -> Hash {
        let mut bytes = [0; 32];
        // SAFETY: CryptoKit's SHA-256 output is exactly 32 bytes.
        unsafe { whatever_sha_finish(self.0.as_ptr(), bytes.as_mut_ptr()) };
        Hash(bytes)
    }
    pub fn digest(data: impl AsRef<[u8]>) -> Hash {
        let mut hash = Self::new();
        hash.update(data);
        hash.finalize()
    }
}
impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: balances exactly one retain, including early exits.
        unsafe { whatever_sha_release(self.0.as_ptr()) };
    }
}
impl io::Write for Sha256 {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Deref for Hash {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
impl From<Hash> for [u8; 32] {
    fn from(hash: Hash) -> Self {
        hash.0
    }
}
impl fmt::LowerHex for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
