//! Local Discord desktop IPC only. Neither socket names nor directories
//! can be supplied by a game script.
use std::io;

#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;

pub async fn connect() -> io::Result<Stream> {
    #[cfg(windows)]
    for index in 0..10 {
        let path = format!(r"\\?\pipe\discord-ipc-{index}");
        if let Ok(stream) = tokio::net::windows::named_pipe::ClientOptions::new().open(path) {
            return Ok(stream);
        }
    }

    #[cfg(unix)]
    {
        use std::path::PathBuf;
        let mut roots = Vec::new();
        for path in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .chain([PathBuf::from("/tmp")])
        {
            if path.is_absolute() && !roots.contains(&path) {
                roots.push(path);
            }
        }
        for root in roots {
            for index in 0..10 {
                if let Ok(stream) = Stream::connect(root.join(format!("discord-ipc-{index}"))).await
                {
                    return Ok(stream);
                }
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "Discord desktop is unavailable",
    ))
}
