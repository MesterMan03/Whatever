use crate::{Platform, PresentationSurface};
pub struct Linux;
impl Platform for Linux {
    type Window = std::sync::Arc<winit::window::Window>;
    const NAME: &'static str = "linux";
    const USE_BUNDLED_SCRIPT_CACHE: bool = true;
    const GRAPHICS: wgpu::Backends = wgpu::Backends::VULKAN;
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
