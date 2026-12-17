use crate::{Platform, PresentationSurface};
use std::{path::PathBuf, sync::OnceLock};

pub struct Mobile;
static DATA: OnceLock<PathBuf> = OnceLock::new();

// Keep an acquired ANativeWindow alive inside wgpu's surface. Android has
// no separate display object.
#[cfg(target_os = "android")]
struct AndroidWindow(winit::platform::android::activity::ndk::native_window::NativeWindow);
#[cfg(target_os = "android")]
impl wgpu::rwh::HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<wgpu::rwh::WindowHandle<'_>, wgpu::rwh::HandleError> {
        self.0.window_handle()
    }
}
#[cfg(target_os = "android")]
impl wgpu::rwh::HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<wgpu::rwh::DisplayHandle<'_>, wgpu::rwh::HandleError> {
        Ok(wgpu::rwh::DisplayHandle::android())
    }
}

pub fn set_data_directory(directory: PathBuf) {
    DATA.get_or_init(|| directory);
}

#[cfg(target_os = "android")]
pub fn debug_value(key: &std::ffi::CStr) -> Option<u8> {
    unsafe extern "C" {
        fn __system_property_get(key: *const std::ffi::c_char, value: *mut std::ffi::c_char)
        -> i32;
    }
    // Android's PROP_VALUE_MAX includes the terminator. Accept one digit only.
    let mut value = [0_u8; 92];
    let len = unsafe { __system_property_get(key.as_ptr(), value.as_mut_ptr().cast()) };
    (len == 1 && value[0].is_ascii_digit()).then(|| value[0] - b'0')
}

pub fn stats_enabled() -> bool {
    #[cfg(target_os = "android")]
    return debug_value(c"debug.whatever.stats").is_some_and(|v| v > 0);
    #[cfg(target_os = "ios")]
    return std::env::var_os("WHATEVER_MOBILE_STATS").is_some();
}

impl Platform for Mobile {
    #[cfg(target_os = "android")]
    type Window = winit::platform::android::activity::ndk::native_window::NativeWindow;
    #[cfg(target_os = "ios")]
    type Window = MetalWindow;
    const USE_BUNDLED_SCRIPT_CACHE: bool = true;
    const NAME: &'static str = std::env::consts::OS;
    #[cfg(target_os = "android")]
    const GRAPHICS: wgpu::Backends = wgpu::Backends::VULKAN;
    #[cfg(target_os = "ios")]
    const GRAPHICS: wgpu::Backends = wgpu::Backends::METAL;
    #[cfg(target_os = "ios")]
    fn create_surface(window: Self::Window) -> anyhow::Result<PresentationSurface> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: Self::GRAPHICS,
            ..Default::default()
        });
        // SAFETY: the iOS host supplies a live CAMetalLayer on the main thread.
        // wgpu retains its own reference until the surface is dropped.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                window.layer.as_ptr(),
            ))?
        };
        Ok(PresentationSurface {
            instance,
            surface,
            width: window.width,
            height: window.height,
            presenter: None,
        })
    }
    #[cfg(target_os = "android")]
    fn create_surface(window: Self::Window) -> anyhow::Result<PresentationSurface> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: Self::GRAPHICS,
            // GFXStream on the x86 emulator may report Vulkan conformance 0.
            #[cfg(target_arch = "x86_64")]
            flags: wgpu::InstanceFlags::default()
                | wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER,
            ..Default::default()
        });
        let width = window.width().max(1) as u32;
        let height = window.height().max(1) as u32;
        let surface = instance.create_surface(AndroidWindow(window))?;
        Ok(PresentationSurface {
            instance,
            surface,
            width,
            height,
            presenter: None,
        })
    }
    fn local_data() -> Option<PathBuf> {
        DATA.get().cloned()
    }
    fn cache_dir() -> Option<PathBuf> {
        Self::local_data().map(|dir| dir.join("cache"))
    }
    fn private_file() -> std::fs::OpenOptions {
        crate::unix::private_file()
    }
    async fn shutdown_signal() -> std::io::Result<()> {
        std::future::pending().await
    }
}

#[cfg(target_os = "ios")]
pub struct MetalWindow {
    layer: std::ptr::NonNull<std::ffi::c_void>,
    width: u32,
    height: u32,
}
#[cfg(target_os = "ios")]
impl MetalWindow {
    /// # Safety
    /// The caller must keep the CAMetalLayer alive on the UIKit thread through create_surface.
    pub unsafe fn new(layer: std::ptr::NonNull<std::ffi::c_void>, width: u32, height: u32) -> Self {
        Self {
            layer,
            width,
            height,
        }
    }
}
