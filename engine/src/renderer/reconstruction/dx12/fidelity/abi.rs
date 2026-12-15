//! Small, version-pinned subset of the FidelityFX API 1.1.4 C interface.
//! Field order and padding match AMD's x64 MSVC headers. See engine/vendor.
//! The application retains the swapchain and drives all dispatches itself.

use std::ffi::{c_char, c_void};
pub type Ptr = *mut c_void;
pub type CreateFn = unsafe extern "C" fn(*mut Ptr, *mut Header, Ptr) -> u32;
pub type DestroyFn = unsafe extern "C" fn(*mut Ptr, Ptr) -> u32;
pub type ConfigureFn = unsafe extern "C" fn(*mut Ptr, *const Header) -> u32;
pub type QueryFn = unsafe extern "C" fn(*mut Ptr, *mut Header) -> u32;
pub type DispatchFn = unsafe extern "C" fn(*mut Ptr, *const Header) -> u32;
pub type Size = [u32; 2];
pub type Pair = [f32; 2];
pub type Rect = [i32; 4];

// ffx_api.h
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Header {
    pub kind: u64,
    pub next: *mut Header,
}

impl Header {
    pub fn new(kind: u64) -> Self {
        Self {
            kind,
            next: std::ptr::null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Backend {
    pub header: Header,
    pub device: Ptr,
}

#[repr(C)]
#[derive(Default)]
pub struct Version {
    pub header: Header,
    pub id: u64,
    pub name: *const c_char,
}

// ffx_api_types.h
pub const RGBA16_FLOAT: u32 = 4;
pub const RGBA8_UNORM: u32 = 10;
pub const RG16_FLOAT: u32 = 18;
pub const R8_UNORM: u32 = 25;
pub const R32_FLOAT: u32 = 28;
pub const UNORDERED_ACCESS: u32 = 1 << 1;
pub const GENERIC_READ: u32 = (1 << 2) | (1 << 3);
pub const TEXTURE_2D: u32 = 2;
pub const USAGE_UAV: u32 = 1 << 1;
pub const USAGE_RENDER_TARGET: u32 = 1;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Resource {
    pub resource: Ptr,
    pub kind: u32,
    pub format: u32,
    pub size: Size,
    pub layers: u32,
    pub mips: u32,
    pub flags: u32,
    pub usage: u32,
    pub state: u32,
}

// ffx_upscale.h
#[repr(C)]
#[derive(Default)]
pub struct CreateUpscale {
    pub header: Header,
    pub flags: u32,
    pub input: Size,
    pub output: Size,
    pub message: Ptr,
}

#[repr(C)]
#[derive(Default)]
pub struct Upscale {
    pub header: Header,
    pub commands: Ptr,
    pub color: Resource,
    pub depth: Resource,
    pub motion: Resource,
    pub exposure: Resource,
    pub reactive: Resource,
    pub transparency: Resource,
    pub output: Resource,
    pub jitter: Pair,
    pub motion_scale: Pair,
    pub input_size: Size,
    pub output_size: Size,
    pub sharpen: bool,
    pub sharpness: f32,
    pub time_ms: f32,
    pub pre_exposure: f32,
    pub reset: bool,
    pub near: f32,
    pub far: f32,
    pub vertical_fov: f32,
    pub meters: f32,
    pub flags: u32,
}

// ffx_framegeneration.h
pub const NO_SWAPCHAIN_NOTIFY: u32 = 1 << 3;

#[repr(C)]
#[derive(Default)]
pub struct CreateGeneration {
    pub header: Header,
    pub flags: u32,
    pub output: Size,
    pub input: Size,
    pub format: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct ConfigureGeneration {
    pub header: Header,
    pub swapchain: Ptr,
    pub present_callback: Ptr,
    pub present_user: Ptr,
    pub generate_callback: Ptr,
    pub generate_user: Ptr,
    pub enabled: bool,
    pub concurrent: bool,
    pub clean_color: Resource,
    pub flags: u32,
    pub only_generated: bool,
    pub rect: Rect,
    pub frame: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct PrepareGeneration {
    pub header: Header,
    pub frame: u64,
    pub flags: u32,
    pub commands: Ptr,
    pub input_size: Size,
    pub jitter: Pair,
    pub motion_scale: Pair,
    pub time_ms: f32,
    pub unused: bool,
    pub near: f32,
    pub far: f32,
    pub vertical_fov: f32,
    pub meters: f32,
    pub depth: Resource,
    pub motion: Resource,
}

#[repr(C)]
#[derive(Default)]
pub struct Generate {
    pub header: Header,
    pub commands: Ptr,
    pub present: Resource,
    pub outputs: [Resource; 4],
    pub count: u32,
    pub reset: bool,
    pub transfer: u32,
    pub luminance: Pair,
    pub rect: Rect,
    pub frame: u64,
}

// These sizes/offsets were measured with sizeof and offsetof on the C++
// SDK headers. A mismatched ABI must fail the build, never reach dispatch.
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<Header>() == 16);
    assert!(size_of::<Resource>() == 48);
    assert!(size_of::<CreateUpscale>() == 48);
    assert!(size_of::<Upscale>() == 432);
    assert!(offset_of!(Upscale, output) == 312);
    assert!(offset_of!(Upscale, near) == 412);
    assert!(offset_of!(Upscale, flags) == 428);
    assert!(size_of::<CreateGeneration>() == 40);
    assert!(size_of::<ConfigureGeneration>() == 144);
    assert!(offset_of!(ConfigureGeneration, clean_color) == 64);
    assert!(offset_of!(ConfigureGeneration, flags) == 112);
    assert!(size_of::<PrepareGeneration>() == 184);
    assert!(offset_of!(PrepareGeneration, depth) == 88);
    assert!(size_of::<Generate>() == 312);
    assert!(offset_of!(Generate, frame) == 304);
};
