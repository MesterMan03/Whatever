use std::sync::Arc;
pub trait PresentNotify: Send + Sync {
    fn pre_present_notify(&self);
}
pub struct PresentationSurface {
    pub instance: wgpu::Instance,
    pub surface: wgpu::Surface<'static>,
    pub width: u32,
    pub height: u32,
    pub presenter: Option<Arc<dyn PresentNotify>>,
}
#[cfg(not(any(target_vendor = "uwp", target_arch = "wasm32", target_os = "ios")))]
impl PresentNotify for winit::window::Window {
    fn pre_present_notify(&self) {
        self.pre_present_notify();
    }
}
#[cfg(not(any(target_vendor = "uwp", target_arch = "wasm32", target_os = "ios")))]
pub(crate) fn desktop(
    window: Arc<winit::window::Window>,
    backends: wgpu::Backends,
) -> anyhow::Result<PresentationSurface> {
    let size = window.inner_size();
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        // Android Emulator's GFXStream can report Vulkan conformance version 0.
        #[cfg(all(target_os = "android", target_arch = "x86_64"))]
        flags: wgpu::InstanceFlags::default()
            | wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER,
        ..Default::default()
    });
    let surface = instance.create_surface(window.clone())?;
    Ok(PresentationSurface {
        instance,
        surface,
        width: size.width,
        height: size.height,
        presenter: Some(window),
    })
}
