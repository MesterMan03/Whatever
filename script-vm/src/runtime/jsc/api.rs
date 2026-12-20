//! Windows and Android load the packaged runtime once. Apple platforms link the system framework.
use super::*;
#[cfg(target_os = "android")]
use libloading::Library;
#[cfg(windows)]
use libloading::os::windows::Library;
use std::ffi::c_void;
use std::sync::OnceLock;

pub(super) type Ref = *mut c_void;
type Callback = unsafe extern "C" fn(Ref, Ref, Ref, usize, *const Ref, *mut Ref) -> Ref;
#[cfg(windows)]
type Terminate = unsafe extern "C" fn(Ref, Ref) -> bool;

#[cfg(all(windows, not(target_vendor = "uwp")))]
fn load_library() -> Result<Library> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let exe = std::env::current_exe()?;
    let path = exe
        .parent()
        .context("missing player directory")?
        .join("jsc")
        .join("JavaScriptCore.dll");
    // Restrict dependencies to the engine directory and System32.
    unsafe {
        Library::load_with_flags(
            &path,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    }
    .with_context(|| {
        format!(
            "Could not load {}. Restore the complete bin/jsc folder or rebuild the game.",
            path.display()
        )
    })
}

#[cfg(target_vendor = "uwp")]
fn load_library() -> Result<Library> {
    #[link(name = "windowsapp")]
    unsafe extern "system" {
        fn LoadPackagedLibrary(name: *const u16, reserved: u32) -> isize;
    }
    let name: Vec<_> = "JavaScriptCore.dll\0".encode_utf16().collect();
    // The package loader resolves only the fixed engine library and its
    // packaged dependencies. The returned reference belongs to Library.
    let module = unsafe { LoadPackagedLibrary(name.as_ptr(), 0) };
    if module == 0 {
        return Err(std::io::Error::last_os_error()).context("load packaged JavaScriptCore");
    }
    Ok(unsafe { Library::from_raw(module) })
}

macro_rules! functions {
    ($( $(#[$attr:meta])* $name:ident($($arg:ty),*) $(-> $out:ty)?;)+) => {
        #[allow(non_snake_case)]
        pub(super) struct Api {
            #[cfg(any(windows, target_os = "android"))]
            _library: Library,
            #[cfg(target_vendor = "uwp")]
            pub(super) installed_count: unsafe extern "C" fn(u32) -> u64,
            #[cfg(target_vendor = "uwp")]
            pub(super) peak_micros: unsafe extern "C" fn(u32) -> u64,
            $( $(#[$attr])* pub(super) $name: unsafe extern "C" fn($($arg),*) $(-> $out)?,)+
        }
        impl Api {
            pub(super) fn load() -> Result<&'static Api> {
                static API: OnceLock<Result<Api, String>> = OnceLock::new();
                API.get_or_init(|| Self::open().map_err(|e|format!("{e:#}")))
                    .as_ref().map_err(|e|anyhow::anyhow!("{e}"))
            }
            #[cfg(any(target_os = "ios", target_os = "macos"))]
            fn open() -> Result<Api> {
                #[link(name = "JavaScriptCore", kind = "framework")]
                unsafe extern "C" {
                    $( $(#[$attr])* fn $name($(_: $arg),*) $(-> $out)?; )+
                }
                Ok(Api { $( $(#[$attr])* $name, )+ })
            }
            #[cfg(windows)]
            fn open() -> Result<Api> {
                let library=load_library()?;
                unsafe {
                    Ok(Api {
                        #[cfg(target_vendor = "uwp")]
                        installed_count: *library.get(b"WhateverJSCInstalledTierCount\0").context("Xbox JSC build required")?,
                        #[cfg(target_vendor = "uwp")]
                        peak_micros: *library.get(b"WhateverJSCTierPeakMicros\0").context("Xbox JSC timings required")?,
                        $( $(#[$attr])* $name: *library.get(concat!(stringify!($name),"\0").as_bytes()).context(stringify!($name))?, )+
                        _library:library,
                    })
                }
            }
            #[cfg(target_os = "android")]
            fn open() -> Result<Api> {
                // NativeActivity's linker namespace resolves this fixed soname in the APK.
                // Keep the handle alive as long as any context can call into the library.
                unsafe {
                    let library = Library::new("libjsc.so").context("load packaged Android JavaScriptCore")?;
                    Ok(Api {
                        $( $(#[$attr])* $name: *library.get(concat!(stringify!($name),"\0").as_bytes()).context(stringify!($name))?, )+
                        _library: library,
                    })
                }
            }
        }
    };
}

functions! {
    JSGlobalContextCreate(Ref) -> Ref;
    JSGlobalContextRelease(Ref);
    #[cfg(target_os = "android")]
    JSContextGetGlobalContext(Ref) -> Ref;
    #[cfg(windows)]
    JSContextGetGroup(Ref) -> Ref;
    #[cfg(windows)]
    JSContextGroupSetExecutionTimeLimit(Ref, f64, Option<Terminate>, Ref);
    #[cfg(windows)]
    JSContextGroupClearExecutionTimeLimit(Ref);
    #[cfg(windows)]
    JSGlobalContextSetUnhandledRejectionCallback(Ref,Ref,*mut Ref);
    JSStringCreateWithCharacters(*const u16,usize) -> Ref;
    JSStringGetLength(Ref) -> usize;
    JSStringGetCharactersPtr(Ref) -> *const u16;
    JSStringRelease(Ref);
    JSValueMakeString(Ref,Ref) -> Ref;
    JSValueIsString(Ref,Ref) -> bool;
    JSValueIsNumber(Ref,Ref) -> bool;
    JSValueToStringCopy(Ref,Ref,*mut Ref) -> Ref;
    JSValueToNumber(Ref,Ref,*mut Ref) -> f64;
    JSValueMakeUndefined(Ref) -> Ref;
    JSValueProtect(Ref,Ref);
    JSValueUnprotect(Ref,Ref);
    JSValueGetTypedArrayType(Ref,Ref,*mut Ref) -> i32;
    JSObjectGetTypedArrayBuffer(Ref,Ref,*mut Ref) -> Ref;
    JSObjectGetTypedArrayByteLength(Ref,Ref,*mut Ref) -> usize;
    JSObjectGetTypedArrayByteOffset(Ref,Ref,*mut Ref) -> usize;
    JSObjectGetArrayBufferBytesPtr(Ref,Ref,*mut Ref) -> *mut u8;
    JSObjectGetArrayBufferByteLength(Ref,Ref,*mut Ref) -> usize;
    JSObjectMakeTypedArray(Ref,i32,usize,*mut Ref) -> Ref;
    JSObjectGetTypedArrayBytesPtr(Ref,Ref,*mut Ref) -> *mut u8;
    JSObjectMakeFunctionWithCallback(Ref,Ref,Callback) -> Ref;
    JSObjectCallAsFunction(Ref,Ref,Ref,usize,*const Ref,*mut Ref) -> Ref;
    JSObjectIsFunction(Ref,Ref) -> bool;
    JSValueIsObject(Ref,Ref) -> bool;
    JSEvaluateScript(Ref,Ref,Ref,Ref,i32,*mut Ref) -> Ref;
    #[cfg(windows)]
    JSGetMemoryUsageStatistics(Ref) -> Ref;
    #[cfg(windows)]
    JSObjectGetProperty(Ref,Ref,Ref,*mut Ref) -> Ref;
}

pub(super) const UINT8: i32 = 3;
pub(super) const F64_ARRAY: i32 = 8;

// Context and values are exclusively owned by the simulation thread. All
// temporary values used here are rooted on its native stack or by the caller.
#[derive(Clone, Copy)]
pub(super) struct ContextRef {
    pub api: &'static Api,
    pub raw: Ref,
}
impl ContextRef {
    fn with_string<R>(self, text: &str, f: impl FnOnce(Ref) -> R) -> R {
        let chars: Vec<_> = text.encode_utf16().collect();
        unsafe {
            let s = (self.api.JSStringCreateWithCharacters)(chars.as_ptr(), chars.len());
            let result = f(s);
            (self.api.JSStringRelease)(s);
            result
        }
    }
    pub fn string(self, text: &str) -> Ref {
        self.with_string(text, |s| unsafe {
            (self.api.JSValueMakeString)(self.raw, s)
        })
    }
    pub fn text(self, value: Ref, max: usize) -> Result<String> {
        unsafe {
            ensure!(
                !value.is_null() && (self.api.JSValueIsString)(self.raw, value),
                "expected a string"
            );
            let s = (self.api.JSValueToStringCopy)(self.raw, value, null_mut());
            ensure!(!s.is_null(), "string conversion failed");
            let n = (self.api.JSStringGetLength)(s);
            let result = if n == 0 {
                Ok(String::new())
            } else if n > max {
                Err(anyhow::anyhow!("string too large"))
            } else {
                let chars = (self.api.JSStringGetCharactersPtr)(s);
                String::from_utf16(std::slice::from_raw_parts(chars, n)).context("invalid UTF-16")
            };
            (self.api.JSStringRelease)(s);
            let result = result?;
            ensure!(result.len() <= max, "string exceeds byte limit");
            Ok(result)
        }
    }
    pub fn number(self, value: Ref) -> Result<f64> {
        unsafe {
            ensure!(
                !value.is_null() && (self.api.JSValueIsNumber)(self.raw, value),
                "expected a number"
            );
            Ok((self.api.JSValueToNumber)(self.raw, value, null_mut()))
        }
    }
    pub fn read_bytes(self, view: Ref, kind: i32, limit: usize) -> Result<Vec<u8>> {
        let a = self.api;
        let c = self.raw;
        unsafe {
            ensure!(
                !view.is_null() && (a.JSValueGetTypedArrayType)(c, view, null_mut()) == kind,
                "invalid typed view"
            );
            let mut err = null_mut();
            let buf = (a.JSObjectGetTypedArrayBuffer)(c, view, &mut err);
            ensure!(err.is_null() && !buf.is_null(), "invalid backing buffer");
            let len = (a.JSObjectGetTypedArrayByteLength)(c, view, &mut err);
            let offset = (a.JSObjectGetTypedArrayByteOffset)(c, view, &mut err);
            let size = (a.JSObjectGetArrayBufferByteLength)(c, buf, &mut err);
            ensure!(
                err.is_null() && len <= limit && offset <= size && len <= size - offset,
                "invalid view range"
            );
            if len == 0 {
                return Ok(Vec::new());
            }
            let bytes = (a.JSObjectGetArrayBufferBytesPtr)(c, buf, &mut err);
            ensure!(err.is_null() && !bytes.is_null(), "detached buffer");
            // No further JS API call, callback or suspension before copying.
            Ok(std::slice::from_raw_parts(bytes.add(offset), len).to_vec())
        }
    }
    pub fn bytes(self, input: &[u8]) -> Result<Ref> {
        let mut err = null_mut();
        unsafe {
            let out = (self.api.JSObjectMakeTypedArray)(self.raw, UINT8, input.len(), &mut err);
            ensure!(
                err.is_null() && !out.is_null(),
                "typed array allocation failed"
            );
            if !input.is_empty() {
                let dst = (self.api.JSObjectGetTypedArrayBytesPtr)(self.raw, out, &mut err);
                ensure!(err.is_null() && !dst.is_null(), "invalid output buffer");
                std::ptr::copy_nonoverlapping(input.as_ptr(), dst, input.len());
            }
            Ok(out)
        }
    }
    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "android"))]
    pub fn memory(self) -> Result<Value> {
        // Use the portable API without private heap counters.
        Ok(
            json!({"backend":"jsc","linearMemoryBytes":null,"heapUsedBytes":null,"heapCapacityBytes":null,"heap_used":0,"rss":0}),
        )
    }
    #[cfg(windows)]
    pub fn memory(self) -> Result<Value> {
        unsafe {
            let data = (self.api.JSGetMemoryUsageStatistics)(self.raw);
            ensure!(!data.is_null(), "missing heap statistics");
            let field = |key| {
                self.with_string(key, |s| {
                    self.number((self.api.JSObjectGetProperty)(
                        self.raw,
                        data,
                        s,
                        null_mut(),
                    ))
                })
            };
            let heap = field("heapSize")? as u64;
            let reserved = field("heapCapacity")? as u64;
            Ok(
                json!({"backend":"jsc","linearMemoryBytes":null,"heapUsedBytes":heap,"heapCapacityBytes":reserved,"heap_used":heap,"rss":reserved.max(heap)}),
            )
        }
    }
    fn checked(self, value: Ref, error: Ref) -> Result<Ref> {
        if !error.is_null() {
            // Do not invoke user-defined conversion hooks after a timeout.
            let reason = self
                .text(error, 8192)
                .unwrap_or_else(|_| "exception or execution time limit exceeded".into());
            anyhow::bail!("JavaScriptCore: {reason}")
        }
        ensure!(!value.is_null(), "JavaScriptCore execution terminated");
        Ok(value)
    }
    pub fn eval(self, source: &str) -> Result<Ref> {
        let mut err = null_mut();
        let value = self.with_string(source, |s| unsafe {
            (self.api.JSEvaluateScript)(self.raw, s, null_mut(), null_mut(), 1, &mut err)
        });
        self.checked(value, err)
    }
    pub fn call(self, func: Ref, args: &[Ref]) -> Result<Ref> {
        let mut err = null_mut();
        let value = unsafe {
            (self.api.JSObjectCallAsFunction)(
                self.raw,
                func,
                null_mut(),
                args.len(),
                args.as_ptr(),
                &mut err,
            )
        };
        self.checked(value, err)
    }
    pub fn require_function(self, func: Ref) -> Result<()> {
        unsafe {
            ensure!(
                (self.api.JSValueIsObject)(self.raw, func)
                    && (self.api.JSObjectIsFunction)(self.raw, func),
                "expected bootstrap function"
            );
        }
        Ok(())
    }
}
