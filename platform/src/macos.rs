use crate::{Platform, PresentationSurface};
pub struct MacOs;
impl Platform for MacOs {
    type Window = std::sync::Arc<winit::window::Window>;
    const NAME: &'static str = "macos";
    const USE_BUNDLED_SCRIPT_CACHE: bool = true;
    const GRAPHICS: wgpu::Backends = wgpu::Backends::METAL;
    fn create_surface(window: Self::Window) -> anyhow::Result<PresentationSurface> {
        crate::surface::desktop(window, Self::GRAPHICS)
    }
    fn private_file() -> std::fs::OpenOptions {
        crate::unix::private_file()
    }
    async fn shutdown_signal() -> std::io::Result<()> {
        crate::unix::shutdown_signal().await
    }
}
