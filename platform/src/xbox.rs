use crate::{Platform, PresentationSurface};
use anyhow::ensure;
use std::{
    ffi::c_void,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};
static ROOTS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
pub fn set_roots(game: &Path, local: &Path) -> anyhow::Result<()> {
    let roots = ROOTS.get_or_init(|| (game.to_owned(), local.to_owned()));
    ensure!(
        roots.0 == game && roots.1 == local,
        "Xbox application roots changed"
    );
    Ok(())
}
pub struct Xbox;
pub struct SwapChainPanel {
    raw: *mut c_void,
    width: u32,
    height: u32,
}
impl SwapChainPanel {
    /// # Safety
    /// The host must keep the queried ISwapChainPanelNative alive through surface creation
    /// and call create_surface on its owning UI thread.
    pub unsafe fn new(raw: *mut c_void, width: u32, height: u32) -> Self {
        Self { raw, width, height }
    }
}
impl Platform for Xbox {
    type Window = SwapChainPanel;
    const NAME: &'static str = "xbox";
    const USE_BUNDLED_SCRIPT_CACHE: bool = true;
    const GRAPHICS: wgpu::Backends = wgpu::Backends::DX12;
    fn create_surface(panel: Self::Window) -> anyhow::Result<PresentationSurface> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: Self::GRAPHICS,
            flags: wgpu::InstanceFlags::empty(),
            ..Default::default()
        });
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::SwapChainPanel(panel.raw))
        }?;
        Ok(PresentationSurface {
            instance,
            surface,
            width: panel.width,
            height: panel.height,
            presenter: None,
        })
    }
    fn game_root() -> Option<PathBuf> {
        ROOTS.get().map(|(game, _)| game.clone())
    }
    fn local_data() -> Option<PathBuf> {
        ROOTS.get().map(|(_, local)| local.clone())
    }
    fn cache_dir() -> Option<PathBuf> {
        Self::local_data().map(|local| local.join("cache"))
    }
    fn private_file() -> std::fs::OpenOptions {
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        options
    }
    fn publish_new_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
        use windows::{Win32::Storage::FileSystem::MoveFileFromAppW, core::HSTRING};
        let source = HSTRING::from(temporary.as_os_str());
        let target = HSTRING::from(destination.as_os_str());
        if source.as_wide().contains(&0) || target.as_wide().contains(&0) {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        }
        // Both strings are terminated and live across the call. This move refuses to replace a file.
        if unsafe { MoveFileFromAppW(&source, &target) }.as_bool() {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    async fn shutdown_signal() -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the Xbox host controls shutdown",
        ))
    }
    // UWP cannot canonicalize directories. Only trust the package and LocalState roots.
    fn resolve_existing(path: &Path) -> std::io::Result<PathBuf> {
        use std::{
            io::{Error, ErrorKind},
            os::windows::fs::MetadataExt,
        };
        let local = Self::local_data();
        let (base, relative) = [
            ROOTS.get().map(|(game, _)| game.as_path()),
            local.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|base| path.strip_prefix(base).ok().map(|rel| (base, rel)))
        .ok_or_else(|| {
            Error::new(
                ErrorKind::PermissionDenied,
                "outside Xbox application folders",
            )
        })?;
        let mut result = base.to_owned();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "invalid Xbox path component",
                ));
            };
            result.push(name);
            if std::fs::symlink_metadata(&result)?.file_attributes() & 0x400 != 0 {
                return Err(Error::new(
                    ErrorKind::PermissionDenied,
                    "reparse point in application path",
                ));
            }
        }
        Ok(result)
    }
}
