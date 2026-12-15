use crate::{Platform, PresentationSurface};
pub struct Web;

impl Platform for Web {
    type Window = web_sys::HtmlCanvasElement;
    const NAME: &'static str = "web";
    const GRAPHICS: wgpu::Backends = wgpu::Backends::BROWSER_WEBGPU;

    fn open_link(url: &str) -> bool {
        web_sys::window().is_some_and(|window| {
            window
                .open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer")
                .is_ok()
        })
    }

    fn create_surface(canvas: Self::Window) -> anyhow::Result<PresentationSurface> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: Self::GRAPHICS,
            ..Default::default()
        });
        let (width, height) = (canvas.width(), canvas.height());
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas))?;
        Ok(PresentationSurface {
            instance,
            surface,
            width,
            height,
            presenter: None,
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("password entry unavailable")]
pub struct PasswordCancelled;
pub struct PromptWindow;
pub fn prompt_password(_: &str, _: Option<&PromptWindow>) -> anyhow::Result<String> {
    anyhow::bail!("encrypted packs aren't supported on Web")
}
