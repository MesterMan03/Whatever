use super::{
    CLSID, Lifetime,
    items::{self, Item, Items, Pidl},
};
use std::{
    cell::OnceCell,
    ffi::{OsString, c_void},
    mem::ManuallyDrop,
    os::windows::ffi::OsStringExt,
    path::Path,
    ptr::null_mut,
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::EnhancedStorage::{PKEY_ItemNameDisplay, PKEY_ItemTypeText, PKEY_Size},
        System::Com::*,
        UI::Shell::{Common::*, PropertiesSystem::PROPERTYKEY, *},
    },
    core::*,
};

struct Location {
    absolute: Pidl,
    source: items::Source,
    path: String,
    tree: Rc<Vec<Item>>,
    id: usize,
}

impl Location {
    fn relative(&self, mut id: usize) -> String {
        let mut parts = Vec::new();
        while id != self.id {
            parts.push(self.tree[id].name.as_str());
            id = self.tree[id].parent;
        }
        parts.reverse();
        parts.join("\\")
    }

    fn child(&self, pidl: *const ITEMIDLIST) -> Result<&Item> {
        let id = unsafe { items::resolve(&self.tree, self.id, pidl)? };
        Ok(&self.tree[id])
    }
}

#[implement(IShellFolder2, IPersistFolder2)]
pub struct Folder {
    location: OnceCell<Location>,
    _lifetime: Lifetime,
}
impl Folder {
    pub fn new() -> Self {
        Self {
            location: OnceCell::new(),
            _lifetime: Lifetime::new(),
        }
    }
    fn here(&self) -> Result<&Location> {
        self.location.get().ok_or_else(|| E_UNEXPECTED.into())
    }
    fn init(&self, location: Location) -> Result<()> {
        self.location.set(location).map_err(|_| E_UNEXPECTED.into())
    }
}

impl IPersist_Impl for Folder_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Ok(CLSID)
    }
}
impl IPersistFolder_Impl for Folder_Impl {
    fn Initialize(&self, pidl: *const ITEMIDLIST) -> Result<()> {
        if pidl.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let path = unsafe {
            let raw = SHGetNameFromIDList(pidl, SIGDN_FILESYSPATH)?;
            let path = OsString::from_wide(raw.as_wide());
            CoTaskMemFree(Some(raw.0.cast()));
            path
        };
        let (tree, source) = items::load(Path::new(&path))?;
        self.init(Location {
            absolute: Pidl::owned(unsafe { ILClone(pidl) })?,
            path: path.to_string_lossy().into_owned(),
            tree: Rc::new(tree),
            source,
            id: 0,
        })
    }
}
impl IPersistFolder2_Impl for Folder_Impl {
    fn GetCurFolder(&self) -> Result<*mut ITEMIDLIST> {
        let cloned = unsafe { ILClone(self.here()?.absolute.0) };
        if cloned.is_null() {
            Err(E_OUTOFMEMORY.into())
        } else {
            Ok(cloned)
        }
    }
}

fn string_result(text: &str) -> Result<STRRET> {
    let value = unsafe { SHStrDupW(&HSTRING::from(text))? };
    Ok(STRRET {
        uType: STRRET_WSTR.0 as u32,
        Anonymous: STRRET_0 { pOleStr: value },
    })
}

impl IShellFolder_Impl for Folder_Impl {
    fn ParseDisplayName(
        &self,
        _: HWND,
        _: Option<&IBindCtx>,
        text: &PCWSTR,
        eaten: *const u32,
        out: *mut *mut ITEMIDLIST,
        attrs: *mut u32,
    ) -> Result<()> {
        unsafe { out.write(null_mut()) };
        let here = self.here()?;
        let text = unsafe { text.to_string() }.map_err(|_| E_INVALIDARG)?;
        let mut id = here.id;
        let mut names = Vec::new();
        for part in text.trim_end_matches('\\').split('\\') {
            let children = &here.tree[id].children;
            id = *children
                .get(part)
                .or_else(|| {
                    children
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(part))
                        .map(|(_, i)| i)
                })
                .ok_or(HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0))?;
            names.push(here.tree[id].name.as_str());
        }
        unsafe {
            out.write(Pidl::encode(names.into_iter())?);
            if !eaten.is_null() {
                eaten.cast_mut().write(text.encode_utf16().count() as u32);
            }
            if !attrs.is_null() {
                *attrs &= here.tree[id].attributes(&here.tree);
            }
        }
        Ok(())
    }

    fn EnumObjects(&self, _: HWND, flags: u32, out: *mut Option<IEnumIDList>) -> HRESULT {
        let Ok(here) = self.here() else {
            return E_UNEXPECTED;
        };
        unsafe { out.write(Some(Items::enumerate(here.tree.clone(), here.id, flags))) };
        S_OK
    }

    fn BindToObject(
        &self,
        pidl: *const ITEMIDLIST,
        _: Option<&IBindCtx>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        unsafe {
            out.write(null_mut());
        }
        let here = self.here()?;
        let id = unsafe { items::resolve(&here.tree, here.id, pidl)? };
        if here.tree[id].file.is_some()
            && unsafe { *iid == IStream::IID || *iid == ISequentialStream::IID }
        {
            return self.BindToStorage(pidl, None, iid, out);
        }
        if here.tree[id].file.is_some() || id == here.id {
            return Err(E_NOINTERFACE.into());
        }
        let path = format!("{}\\{}", here.path, here.relative(id));
        let child = Folder::new();
        child.init(Location {
            absolute: Pidl::owned(unsafe { ILCombine(Some(here.absolute.0), Some(pidl)) })?,
            path,
            tree: here.tree.clone(),
            source: here.source.clone(),
            id,
        })?;
        let folder: IShellFolder2 = child.into();
        unsafe { folder.query(iid, out).ok() }
    }

    fn BindToStorage(
        &self,
        pidl: *const ITEMIDLIST,
        _: Option<&IBindCtx>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        unsafe { out.write(null_mut()) };
        let here = self.here()?;
        let file = here.child(pidl)?.file.ok_or(E_NOINTERFACE)?;
        let stream = super::stream::Archive::open(&here.source)?.stream(file.index)?;
        unsafe { stream.query(iid, out).ok() }
    }

    fn CompareIDs(&self, flags: LPARAM, a: *const ITEMIDLIST, b: *const ITEMIDLIST) -> HRESULT {
        let Ok(here) = self.here() else {
            return E_UNEXPECTED;
        };
        let (Ok(left), Ok(right)) = (unsafe {
            (
                items::resolve(&here.tree, here.id, a),
                items::resolve(&here.tree, here.id, b),
            )
        }) else {
            return E_INVALIDARG;
        };
        let (x, y) = (&here.tree[left], &here.tree[right]);
        let order = if x.parent != y.parent {
            here.relative(left).cmp(&here.relative(right))
        } else {
            x.file
                .is_some()
                .cmp(&y.file.is_some())
                .then_with(|| match flags.0 & 0xffff {
                    1 => x.kind().cmp(&y.kind()),
                    2 => x.size().cmp(&y.size()),
                    _ => std::cmp::Ordering::Equal,
                })
                .then_with(|| x.name.to_lowercase().cmp(&y.name.to_lowercase()))
        };
        HRESULT(order as i16 as u16 as i32)
    }

    fn CreateViewObject(&self, _: HWND, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        unsafe {
            out.write(null_mut());
            if *iid != IShellView::IID {
                return Err(E_NOINTERFACE.into());
            }
            let mut config = SFV_CREATE {
                cbSize: size_of::<SFV_CREATE>() as u32,
                pshf: ManuallyDrop::new(Some(self.to_interface::<IShellFolder2>().cast()?)),
                ..Default::default()
            };
            let view = SHCreateShellFolderView(&config);
            ManuallyDrop::drop(&mut config.pshf);
            view?.query(iid, out).ok()
        }
    }

    fn GetAttributesOf(
        &self,
        count: u32,
        ids: *const *const ITEMIDLIST,
        mask: *mut u32,
    ) -> Result<()> {
        let here = self.here()?;
        unsafe {
            if count == 0 {
                *mask &= here.tree[here.id].attributes(&here.tree);
            } else {
                for &pidl in std::slice::from_raw_parts(ids, count as usize) {
                    *mask &= here.child(pidl)?.attributes(&here.tree);
                }
            }
        }
        Ok(())
    }

    fn GetUIObjectOf(
        &self,
        _: HWND,
        count: u32,
        ids: *const *const ITEMIDLIST,
        iid: *const GUID,
        _: *const u32,
        out: *mut *mut c_void,
    ) -> Result<()> {
        let here = self.here()?;
        unsafe {
            out.write(null_mut());
            if count == 0 || ids.is_null() {
                return Err(E_INVALIDARG.into());
            }
            let selection = std::slice::from_raw_parts(ids, count as usize);
            let item = here.child(selection[0])?;
            if *iid == IDataObject::IID || *iid == IContextMenu::IID {
                use super::menu::Target;
                let mut ids = Vec::with_capacity(selection.len());
                let mut seen = std::collections::HashSet::new();
                for &pidl in selection {
                    let id = items::resolve(&here.tree, here.id, pidl)?;
                    if id == here.id
                        || (count > 1 && here.tree[id].parent != here.id)
                        || !seen.insert(id)
                    {
                        return Err(E_INVALIDARG.into());
                    }
                    ids.push(id);
                }
                let data = super::transfer::selection(here.source.clone(), here.tree.clone(), ids)?;
                if *iid == IDataObject::IID {
                    return data.query(iid, out).ok();
                }
                let target = if count > 1 {
                    Target::Multiple
                } else {
                    match item.file {
                        Some(member) => Target::File(here.source.clone(), member.index),
                        None => Target::Folder(Pidl::owned(ILCombine(
                            Some(here.absolute.0),
                            Some(selection[0]),
                        ))?),
                    }
                };
                return super::menu::Open::menu(target, data).query(iid, out).ok();
            }
            if count == 1 && (*iid == IExtractIconW::IID || *iid == IExtractIconA::IID) {
                if item.file.is_some() && *iid == IExtractIconW::IID {
                    return super::icon::for_file(&item.name).query(iid, out).ok();
                }
                let icon: IDefaultExtractIconInit = SHCreateDefaultExtractIcon()?;
                icon.SetNormalIcon(w!("shell32.dll"), if item.file.is_none() { 3 } else { 0 })?;
                if item.file.is_none() {
                    icon.SetOpenIcon(w!("shell32.dll"), 4)?;
                }
                return icon.query(iid, out).ok();
            }
        }
        Err(E_NOINTERFACE.into())
    }

    fn GetDisplayNameOf(
        &self,
        pidl: *const ITEMIDLIST,
        flags: SHGDNF,
        out: *mut STRRET,
    ) -> Result<()> {
        let here = self.here()?;
        let id = unsafe { items::resolve(&here.tree, here.id, pidl)? };
        let value = if flags.0 & SHGDN_FORPARSING.0 == 0 {
            string_result(&here.tree[id].name)?
        } else if flags.0 & SHGDN_INFOLDER.0 != 0 {
            string_result(&here.relative(id))?
        } else {
            string_result(&format!("{}\\{}", here.path, here.relative(id)))?
        };
        unsafe { out.write(value) };
        Ok(())
    }

    fn SetNameOf(
        &self,
        _: HWND,
        _: *const ITEMIDLIST,
        _: &PCWSTR,
        _: SHGDNF,
        _: *mut *mut ITEMIDLIST,
    ) -> Result<()> {
        Err(E_ACCESSDENIED.into())
    }
}

const COLUMNS: [(PROPERTYKEY, &str, i32); 3] = [
    (PKEY_ItemNameDisplay, "Name", 36),
    (PKEY_ItemTypeText, "Type", 18),
    (PKEY_Size, "Size", 12),
];

impl IShellFolder2_Impl for Folder_Impl {
    fn GetDefaultSearchGUID(&self) -> Result<GUID> {
        Err(E_NOTIMPL.into())
    }
    fn EnumSearches(&self) -> Result<IEnumExtraSearch> {
        Err(E_NOTIMPL.into())
    }
    fn GetDefaultColumn(&self, _: u32, sort: *mut u32, display: *mut u32) -> Result<()> {
        unsafe {
            if !sort.is_null() {
                sort.write(0);
            }
            if !display.is_null() {
                display.write(0);
            }
        }
        Ok(())
    }
    fn GetDefaultColumnState(&self, col: u32) -> Result<SHCOLSTATE> {
        let ty = match col {
            0 | 1 => SHCOLSTATE_TYPE_STR,
            2 => SHCOLSTATE_TYPE_INT,
            _ => return Err(E_INVALIDARG.into()),
        };
        Ok(SHCOLSTATE(SHCOLSTATE_ONBYDEFAULT.0 | ty.0))
    }
    fn GetDetailsEx(&self, pidl: *const ITEMIDLIST, key: *const PROPERTYKEY) -> Result<VARIANT> {
        let item = self.here()?.child(pidl)?;
        let key = unsafe { key.as_ref() }.ok_or(E_INVALIDARG)?;
        if *key == PKEY_ItemNameDisplay {
            Ok(item.name.as_str().into())
        } else if *key == PKEY_ItemTypeText {
            Ok(item.kind().as_str().into())
        } else if *key == PKEY_Size {
            Ok(item.size().map(VARIANT::from).unwrap_or_default())
        } else {
            Err(E_NOTIMPL.into())
        }
    }
    fn GetDetailsOf(
        &self,
        pidl: *const ITEMIDLIST,
        col: u32,
        out: *mut SHELLDETAILS,
    ) -> Result<()> {
        let (_, title, width) = *COLUMNS.get(col as usize).ok_or(E_INVALIDARG)?;
        let text = if pidl.is_null() {
            title.into()
        } else {
            let item = self.here()?.child(pidl)?;
            match col {
                0 => item.name.clone(),
                1 => item.kind(),
                _ => match item.size() {
                    Some(size) => unsafe {
                        StrFormatByteSizeW(size as i64, &mut [0; 64]).to_string()?
                    },
                    None => String::new(),
                },
            }
        };
        unsafe {
            out.write_unaligned(SHELLDETAILS {
                fmt: i32::from(col == 2),
                cxChar: width,
                str: string_result(&text)?,
            })
        };
        Ok(())
    }
    fn MapColumnToSCID(&self, col: u32, out: *mut PROPERTYKEY) -> Result<()> {
        unsafe { out.write(COLUMNS.get(col as usize).ok_or(E_INVALIDARG)?.0) };
        Ok(())
    }
}
