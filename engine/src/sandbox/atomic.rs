use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Stage in the same directory so replacement stays on one filesystem.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    for _ in 0..64 {
        let temp = path.with_file_name(format!(
            ".whatever-save-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if temp == path {
            continue;
        }
        let result = {
            let mut file = match fs::File::create_new(&temp) {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            file.write_all(bytes).and_then(|_| file.sync_all())
        };
        let result = result.and_then(|_| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "unable to allocate a save staging file",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replaces_whole_file_and_cleans_failed_staging() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("whatever-save-test-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let save = dir.join("slot");
        atomic_write(&save, b"first")?;
        atomic_write(&save, b"second")?;
        assert_eq!(fs::read(&save)?, b"second");
        let invalid = dir.join("directory");
        fs::create_dir(&invalid)?;
        assert!(atomic_write(&invalid, b"data").is_err());
        assert_eq!(fs::read_dir(&dir)?.count(), 2);
        fs::remove_dir_all(dir)
    }
}
