//! Resolve the same per-extension icons Explorer uses for loose files.
//! Only a synthetic name reaches the Shell. No archive bytes are extracted here.
use super::Lifetime;
use std::path::Path;
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[implement(IExtractIconW)]
struct FileIcon {
    name: HSTRING,
    _lifetime: Lifetime,
}

pub fn for_file(name: &str) -> IExtractIconW {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    FileIcon {
        name: HSTRING::from(format!("WhateverArchive.{}", ext.to_lowercase())),
        _lifetime: Lifetime::new(),
    }
    .into()
}

impl FileIcon {
    fn get(&self, small: bool) -> Result<HICON> {
        let mut info = SHFILEINFOW::default();
        let size = if small {
            SHGFI_SMALLICON
        } else {
            SHGFI_LARGEICON
        };
        let result = unsafe {
            SHGetFileInfoW(
                &self.name,
                FILE_ATTRIBUTE_NORMAL,
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | size,
            )
        };
        if result == 0 || info.hIcon.is_invalid() {
            return Err(E_FAIL.into());
        }
        Ok(info.hIcon)
    }
}

impl IExtractIconW_Impl for FileIcon_Impl {
    fn GetIconLocation(
        &self,
        _: u32,
        buffer: PWSTR,
        capacity: u32,
        index: *mut i32,
        flags: *mut u32,
    ) -> Result<()> {
        if self.name.len() >= capacity as usize {
            return Err(HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0).into());
        }
        unsafe {
            buffer
                .0
                .copy_from_nonoverlapping(self.name.as_ptr(), self.name.len() + 1);
            index.write(0);
            flags.write(GIL_NOTFILENAME | GIL_PERCLASS);
        }
        Ok(())
    }

    fn Extract(
        &self,
        _: &PCWSTR,
        _: u32,
        large: *mut HICON,
        small: *mut HICON,
        _: u32,
    ) -> Result<()> {
        unsafe {
            if !large.is_null() {
                large.write(HICON::default());
            }
            if !small.is_null() {
                small.write(HICON::default());
            }
            if !large.is_null() {
                large.write(self.get(false)?);
            }
            if !small.is_null() {
                match self.get(true) {
                    Ok(icon) => small.write(icon),
                    Err(error) => {
                        if !large.is_null() {
                            let _ = DestroyIcon(large.replace(HICON::default()));
                        }
                        return Err(error);
                    }
                }
            }
        }
        Ok(())
    }
}
