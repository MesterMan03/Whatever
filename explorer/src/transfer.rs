//! Windows virtual files. The clipboard and drag source advertise a copy,
//! never the archive's filesystem path or a writable filesystem selection.
use super::{
    Lifetime,
    items::{Item, Member, Source},
    stream::Archive,
};
use std::{
    cell::{OnceCell, RefCell},
    mem::ManuallyDrop,
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{Com::*, DataExchange::RegisterClipboardFormatW, Memory::*, Ole::*},
        UI::Shell::*,
    },
    core::*,
};

struct Part {
    path: String,
    file: Option<Member>,
}

fn collect(tree: &[Item], id: usize, path: String, parts: &mut Vec<Part>) -> Result<()> {
    let item = &tree[id];
    if path.encode_utf16().count() >= 260 {
        return Err(HRESULT::from_win32(ERROR_FILENAME_EXCED_RANGE.0).into());
    }
    parts.push(Part {
        path: path.clone(),
        file: item.file,
    });
    for &child in item.children.values() {
        collect(tree, child, format!("{path}\\{}", tree[child].name), parts)?;
    }
    Ok(())
}

#[implement(IDataObject)]
struct Transfer {
    source: Source,
    tree: Rc<Vec<Item>>,
    ids: Vec<usize>,
    parts: OnceCell<Vec<Part>>,
    archive: OnceCell<Rc<Archive>>,
    formats: [FORMATETC; 3],
    // Shell drag helpers attach their own visual feedback here.
    feedback: IDataObject,
    attached: RefCell<Vec<u16>>,
    _lifetime: Lifetime,
}

pub fn selection(source: Source, tree: Rc<Vec<Item>>, ids: Vec<usize>) -> Result<IDataObject> {
    let format = |name: PCWSTR, medium: TYMED, index: i32| -> Result<FORMATETC> {
        let id = unsafe { RegisterClipboardFormatW(name) };
        if id == 0 {
            return Err(Error::from_win32());
        }
        Ok(FORMATETC {
            cfFormat: id as u16,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: index,
            tymed: medium.0 as u32,
            ..Default::default()
        })
    };
    Ok(Transfer {
        source,
        tree,
        ids,
        parts: OnceCell::new(),
        archive: OnceCell::new(),
        formats: [
            format(CFSTR_FILEDESCRIPTORW, TYMED_HGLOBAL, -1)?,
            format(CFSTR_FILECONTENTS, TYMED_ISTREAM, 0)?,
            format(CFSTR_PREFERREDDROPEFFECT, TYMED_HGLOBAL, -1)?,
        ],
        attached: RefCell::default(),
        feedback: unsafe { SHCreateDataObject(None, None, None)? },
        _lifetime: Lifetime::new(),
    }
    .into())
}

fn global(size: usize, fill: impl FnOnce(*mut u8)) -> Result<STGMEDIUM> {
    unsafe {
        let handle = GlobalAlloc(GHND, size)?;
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            let _ = GlobalFree(handle);
            return Err(E_OUTOFMEMORY.into());
        }
        fill(ptr.cast());
        let _ = GlobalUnlock(handle);
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: handle },
            ..Default::default()
        })
    }
}

impl Transfer {
    fn parts(&self) -> Result<&[Part]> {
        if self.parts.get().is_none() {
            let mut parts = Vec::new();
            for &id in &self.ids {
                collect(&self.tree, id, self.tree[id].name.clone(), &mut parts)?;
            }
            let _ = self.parts.set(parts);
        }
        self.parts
            .get()
            .map(Vec::as_slice)
            .ok_or_else(|| E_UNEXPECTED.into())
    }

    fn descriptors(&self) -> Result<STGMEDIUM> {
        let parts = self.parts()?;
        let size = parts
            .len()
            .checked_mul(size_of::<FILEDESCRIPTORW>())
            .and_then(|n| n.checked_add(4))
            .ok_or(E_OUTOFMEMORY)?;
        global(size, |ptr| unsafe {
            ptr.cast::<u32>().write(parts.len() as u32);
            let dst = ptr.add(4).cast::<FILEDESCRIPTORW>();
            for (i, part) in parts.iter().enumerate() {
                let mut name = [0u16; 260];
                for (unit, c) in name.iter_mut().zip(part.path.encode_utf16()) {
                    *unit = c;
                }
                let mut d = FILEDESCRIPTORW {
                    dwFlags: (FD_ATTRIBUTES.0 | FD_UNICODE.0 | FD_PROGRESSUI.0) as u32,
                    dwFileAttributes: FILE_ATTRIBUTE_DIRECTORY.0,
                    cFileName: name,
                    ..Default::default()
                };
                if let Some(file) = part.file {
                    d.dwFlags |= FD_FILESIZE.0 as u32;
                    d.dwFileAttributes = FILE_ATTRIBUTE_NORMAL.0;
                    d.nFileSizeHigh = (file.size >> 32) as u32;
                    d.nFileSizeLow = file.size as u32;
                }
                dst.add(i).write_unaligned(d);
            }
        })
    }

    fn content(&self, index: i32) -> Result<STGMEDIUM> {
        let file = self
            .parts()?
            .get(index as usize)
            .and_then(|p| p.file)
            .ok_or(DV_E_LINDEX)?;
        if self.archive.get().is_none() {
            let _ = self.archive.set(Archive::open(&self.source)?);
        }
        let stream = self.archive.get().ok_or(E_UNEXPECTED)?.stream(file.index)?;
        Ok(STGMEDIUM {
            tymed: TYMED_ISTREAM.0 as u32,
            u: STGMEDIUM_0 {
                pstm: ManuallyDrop::new(Some(stream)),
            },
            ..Default::default()
        })
    }
}

impl IDataObject_Impl for Transfer_Impl {
    fn GetData(&self, ptr: *const FORMATETC) -> Result<STGMEDIUM> {
        let fmt = unsafe { ptr.as_ref() }.ok_or(E_POINTER)?;
        self.QueryGetData(ptr).ok()?;
        match self.formats.iter().position(|f| f.cfFormat == fmt.cfFormat) {
            Some(0) => self.descriptors(),
            Some(1) => self.content(fmt.lindex),
            Some(2) => global(4, |p| unsafe { p.cast::<u32>().write(DROPEFFECT_COPY.0) }),
            _ => unsafe { self.feedback.GetData(ptr) },
        }
    }
    fn QueryGetData(&self, ptr: *const FORMATETC) -> HRESULT {
        let Some(fmt) = (unsafe { ptr.as_ref() }) else {
            return E_POINTER;
        };
        let Some(supported) = self.formats.iter().find(|f| f.cfFormat == fmt.cfFormat) else {
            if !self.attached.borrow().contains(&fmt.cfFormat) {
                return DV_E_FORMATETC;
            }
            return unsafe { self.feedback.QueryGetData(ptr) };
        };
        if supported.dwAspect != fmt.dwAspect {
            return DV_E_DVASPECT;
        }
        if supported.tymed & fmt.tymed == 0 {
            return DV_E_TYMED;
        }
        if supported.lindex == -1 && fmt.lindex != -1 {
            return DV_E_LINDEX;
        }
        S_OK
    }
    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        unsafe {
            if direction == DATADIR_GET.0 as u32 {
                SHCreateStdEnumFmtEtc(&self.formats)
            } else {
                self.feedback.EnumFormatEtc(direction)
            }
        }
    }
    fn SetData(
        &self,
        ptr: *const FORMATETC,
        medium: *const STGMEDIUM,
        release: BOOL,
    ) -> Result<()> {
        let fmt = unsafe { ptr.as_ref() }.ok_or(E_POINTER)?;
        if self.formats.iter().any(|f| f.cfFormat == fmt.cfFormat) {
            return Err(E_ACCESSDENIED.into());
        }
        unsafe {
            self.feedback.SetData(ptr, medium, release)?;
        }
        let mut attached = self.attached.borrow_mut();
        if !attached.contains(&fmt.cfFormat) {
            attached.push(fmt.cfFormat);
        }
        Ok(())
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe { out.write(FORMATETC::default()) }
        DATA_S_SAMEFORMATETC
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Option<&IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

pub fn choose_destination(owner: HWND, data: &IDataObject) -> Result<()> {
    unsafe {
        let picker: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        picker.SetOptions(
            picker.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
        )?;
        picker.SetTitle(w!("Copy to folder"))?;
        picker.SetOkButtonLabel(w!("Copy here"))?;
        match picker.Show(owner) {
            Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Ok(()),
            result => result?,
        }
        let dest = super::items::Pidl::owned(SHGetIDListFromObject(&picker.GetResult()?)?)?;
        drop_into(owner, &dest, data)
    }
}

// Let the Windows filesystem drop target handle progress, cancellation,
// filename conflicts and the choice of destination.
pub(super) fn drop_into(owner: HWND, dest: &super::items::Pidl, data: &IDataObject) -> Result<()> {
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    unsafe {
        let folder: IShellFolder = SHBindToObject(None, dest.0, None)?;
        let target: IDropTarget = folder.CreateViewObject(owner)?;
        let mut effect = DROPEFFECT_COPY;
        target.DragEnter(data, MK_LBUTTON, POINTL::default(), &mut effect)?;
        if effect != DROPEFFECT_COPY {
            target.DragLeave()?;
            return Err(E_ACCESSDENIED.into());
        }
        target.Drop(data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)
    }
}
