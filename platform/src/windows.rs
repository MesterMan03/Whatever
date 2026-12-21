use crate::{Platform, PresentationSurface};
pub struct Windows;
impl Platform for Windows {
    type Window = std::sync::Arc<winit::window::Window>;
    const NAME: &'static str = "windows";
    const USE_BUNDLED_SCRIPT_CACHE: bool = true;
    const GRAPHICS: wgpu::Backends = wgpu::Backends::DX12;
    fn create_surface(window: Self::Window) -> anyhow::Result<PresentationSurface> {
        crate::surface::desktop(window, Self::GRAPHICS)
    }
    fn private_file() -> std::fs::OpenOptions {
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        options
    }
    async fn shutdown_signal() -> std::io::Result<()> {
        let mut breaks = tokio::signal::windows::ctrl_break()?;
        tokio::select! {result=tokio::signal::ctrl_c()=>result,_=breaks.recv()=>Ok(())}
    }
}
