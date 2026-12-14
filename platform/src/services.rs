use crate::PresentationSurface;
use std::{
    fs,
    future::Future,
    io,
    path::{Path, PathBuf},
};

/// Services required by the runtime. Only the selected backend participates in a native build.
pub trait Platform {
    type Window;
    const NAME: &'static str;
    const USE_BUNDLED_SCRIPT_CACHE: bool = false;
    const GRAPHICS: wgpu::Backends;
    fn create_surface(window: Self::Window) -> anyhow::Result<PresentationSurface>;
    fn local_data() -> Option<PathBuf> {
        // Windows Known Folders ignore changes to LOCALAPPDATA in the
        // child's environment. Give non-interactive tests a private root.
        if std::env::var_os("WHATEVER_BACKGROUND_TEST").as_deref()
            == Some(std::ffi::OsStr::new("1"))
            && let Some(path) = std::env::var_os("WHATEVER_TEST_STORAGE")
        {
            return Some(PathBuf::from(path)).filter(|dir| dir.is_absolute());
        }
        dirs::data_local_dir()
    }
    fn cache_dir() -> Option<PathBuf> {
        dirs::cache_dir()
    }
    fn open_audio_output()
    -> Result<(rodio::OutputStream, rodio::OutputStreamHandle), rodio::StreamError> {
        rodio::OutputStream::try_default()
    }
    fn game_root() -> Option<PathBuf> {
        None
    }
    fn resolve_existing(path: &Path) -> io::Result<PathBuf> {
        path.canonicalize()
    }
    fn private_file() -> fs::OpenOptions;
    /// Atomically publish a complete sibling file only if the destination is absent.
    /// The caller cleans up the temporary name if it still exists.
    fn publish_new_file(temporary: &Path, destination: &Path) -> io::Result<()> {
        fs::hard_link(temporary, destination)
    }
    fn shutdown_signal() -> impl Future<Output = io::Result<()>>;
}
