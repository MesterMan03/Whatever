//! Load only the pinned optional Windows provider beside the executable.
//! No imports at process startup and no search in the game's working directory.
use super::abi::*;
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::io::Read;
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows::{
    Win32::{
        Graphics::Direct3D12::ID3D12Device,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{Interface, PCSTR, PCWSTR},
};

const LIBRARY: &str = "amd_fidelityfx_dx12.dll";
const DIGEST: &str = "12a5081257ec95b0b53ad51b4a87fb3c03f97fe0bbb59f9496968f8d50ef93a6";

struct Api {
    create: CreateFn,
    destroy: DestroyFn,
    configure: ConfigureFn,
    query: QueryFn,
    dispatch: DispatchFn,
}

impl Api {
    fn open() -> Result<Self> {
        let file = std::env::current_exe()?.with_file_name(LIBRARY);
        #[cfg(test)]
        let file = if file.is_file() {
            file
        } else {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("vendor/fsr3")
                .join(LIBRARY)
        };
        let wide: Vec<_> = file.as_os_str().encode_wide().chain([0]).collect();
        // FILE_SHARE_READ keeps the exact verified file in place through load.
        let mut reader = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&file)
            .with_context(|| format!("open {LIBRARY}"))?;
        ensure!(
            reader.metadata()?.len() == 6_675_664,
            "unexpected {LIBRARY} size"
        );
        let mut data = Vec::new();
        reader.read_to_end(&mut data)?;
        ensure!(
            format!("{:x}", Sha256::digest(&data)) == DIGEST,
            "unexpected {LIBRARY} revision"
        );
        // SAFETY: the absolute path and all five function signatures are
        // pinned to the same AMD build. One module reference is retained for
        // the process lifetime, as are the immutable function pointers.
        unsafe {
            let module = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
            macro_rules! function {
                ($name:literal,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(module, PCSTR(concat!($name, "\0").as_ptr()))
                            .context($name)?,
                    )
                };
            }
            Ok(Self {
                create: function!("ffxCreateContext", CreateFn),
                destroy: function!("ffxDestroyContext", DestroyFn),
                configure: function!("ffxConfigure", ConfigureFn),
                query: function!("ffxQuery", QueryFn),
                dispatch: function!("ffxDispatch", DispatchFn),
            })
        }
    }

    fn shared() -> Result<&'static Api> {
        static API: OnceLock<Result<Api, String>> = OnceLock::new();
        API.get_or_init(|| Self::open().map_err(|e| format!("{e:#}")))
            .as_ref()
            .map_err(|message| anyhow::anyhow!("{message}"))
    }
}

fn check(code: u32, action: &str) -> Result<()> {
    ensure!(code == 0, "FidelityFX {action} returned {code}");
    Ok(())
}

pub(super) struct Context {
    api: &'static Api,
    handle: Ptr,
    _device: ID3D12Device,
    _backend: Box<Backend>,
    pub version: String,
}

// SAFETY: the context is exclusively owned by a renderer. The underlying
// D3D12 device supports multithreaded access. No SDK state is shared between
// renderer threads and every command requires a mutable borrow.
unsafe impl Send for Context {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Upscaling,
    Generation,
}

impl Context {
    pub fn new(device: &ID3D12Device, effect: Effect, input: Size, output: Size) -> Result<Self> {
        let api = Api::shared()?;
        let mut backend = Box::new(Backend {
            header: Header::new(2),
            device: device.as_raw(),
        });
        let next = std::ptr::addr_of_mut!(backend.header);
        let mut upscale = CreateUpscale {
            header: Header {
                kind: 0x10000,
                next,
            },
            input,
            output,
            ..Default::default()
        };
        let mut generation = CreateGeneration {
            header: Header {
                kind: 0x20001,
                next,
            },
            output,
            input,
            format: RGBA8_UNORM,
            ..Default::default()
        };
        let header = match effect {
            Effect::Upscaling => std::ptr::from_mut(&mut upscale).cast(),
            Effect::Generation => std::ptr::from_mut(&mut generation).cast(),
        };
        let mut handle = null_mut();
        // SAFETY: each C descriptor begins with the requested header. The
        // only non-null input pointers remain alive for the context lifetime.
        check(
            unsafe { (api.create)(&mut handle, header, null_mut()) },
            "create",
        )?;
        ensure!(!handle.is_null(), "no FidelityFX context");
        let mut ctx = Self {
            api,
            handle,
            _device: device.clone(),
            _backend: backend,
            version: String::new(),
        };
        let mut version = Version {
            header: Header::new(6),
            ..Default::default()
        };
        // SAFETY: reads a static version string owned by the loaded provider.
        unsafe {
            check(
                (api.query)(&mut ctx.handle, std::ptr::from_mut(&mut version).cast()),
                "query provider",
            )?;
            ensure!(!version.name.is_null(), "missing FidelityFX version");
            ctx.version = CStr::from_ptr(version.name).to_string_lossy().into_owned();
        }
        tracing::info!(
            "AMD FidelityFX {effect:?} {} · {}×{} → {}×{}",
            ctx.version,
            input[0],
            input[1],
            output[0],
            output[1]
        );
        Ok(ctx)
    }

    pub fn configure(&mut self, desc: &ConfigureGeneration) -> Result<()> {
        // SAFETY: this SDK copies the scalar settings. No swapchain, callbacks
        // or UI textures are passed in the manual dispatch path.
        check(
            unsafe { (self.api.configure)(&mut self.handle, std::ptr::from_ref(desc).cast()) },
            "configure frame generation",
        )
    }
    /// The descriptor must be one of the ABI structs with the matching tag
    /// and references valid through recording and GPU completion.
    pub unsafe fn dispatch(&mut self, header: *const Header) -> Result<()> {
        check(
            unsafe { (self.api.dispatch)(&mut self.handle, header) },
            "dispatch",
        )
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the queue owner retires all packets before dropping the
        // contexts. Use the same null allocator used at creation.
        let code = unsafe { (self.api.destroy)(&mut self.handle, null_mut()) };
        if code != 0 {
            tracing::warn!("FidelityFX context destroy returned {code}");
        }
    }
}
