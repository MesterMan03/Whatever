//! In-process, apartment-threaded Explorer namespace for Whatever archives.
#![cfg(all(windows, not(target_vendor = "uwp")))]
#![allow(non_snake_case)]

mod folder;
mod icon;
#[path = "../../engine/src/packing/index.rs"]
mod index;
mod items;
mod menu;
mod preview;
mod stream;
#[cfg(test)]
mod tests;
mod transfer;

use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicUsize, Ordering},
};
use windows::{
    Win32::{Foundation::*, System::Com::*, UI::Shell::IShellFolder2},
    core::*,
};

const CLSID: GUID = GUID::from_u128(0x1e058df4_d9ff_44cd_8cb2_640c06761a63);
static LIVE: AtomicUsize = AtomicUsize::new(0);

struct Lifetime;
impl Lifetime {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::Relaxed);
        Self
    }
}
impl Drop for Lifetime {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Release);
    }
}

#[implement(IClassFactory)]
struct Factory(Lifetime);
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Option<&IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        unsafe { out.write(null_mut()) };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let folder: IShellFolder2 = folder::Folder::new().into();
        unsafe { folder.query(iid, out).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LIVE.fetch_add(1, Ordering::Relaxed);
        } else {
            LIVE.fetch_sub(1, Ordering::Release);
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe {
        out.write(null_mut());
        if *class != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory(Lifetime::new()).into();
        factory.query(iid, out)
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
