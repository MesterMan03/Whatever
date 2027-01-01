use super::{Lifetime, index};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
    ptr::null_mut,
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, SystemServices::*},
        UI::Shell::{Common::ITEMIDLIST, *},
    },
    core::*,
};

#[derive(Default)]
pub struct Item {
    pub name: String,
    pub parent: usize,
    pub file: Option<Member>,
    pub children: BTreeMap<String, usize>,
}

#[derive(Clone, Copy)]
pub struct Member {
    pub index: usize,
    pub size: u64,
}

#[derive(Clone)]
pub struct Source {
    pub path: PathBuf,
    pub digest: String,
}

impl Item {
    pub fn size(&self) -> Option<u64> {
        self.file.map(|member| member.size)
    }

    pub fn attributes(&self, tree: &[Item]) -> u32 {
        let mut flags = SFGAO_READONLY | SFGAO_CANCOPY;
        if self.file.is_none() {
            flags |= SFGAO_FOLDER | SFGAO_BROWSABLE;
            if self.children.values().any(|&i| tree[i].file.is_none()) {
                flags |= SFGAO_HASSUBFOLDER;
            }
        } else {
            flags |= SFGAO_STREAM;
        }
        flags.0
    }

    pub fn kind(&self) -> String {
        if self.file.is_none() {
            return "File folder".into();
        }
        match Path::new(&self.name).extension().and_then(|e| e.to_str()) {
            Some(ext) => format!("{} file", ext.to_uppercase()),
            None => "File".into(),
        }
    }
}

pub fn read(path: &Path) -> Result<(File, Vec<index::Entry>, String, bool)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .ok_or(E_INVALIDARG)?;
    let single = ext.eq_ignore_ascii_case("wmod");
    if !single && !ext.eq_ignore_ascii_case("wpak") {
        return Err(E_INVALIDARG.into());
    }
    let mut file = File::open(path)?;
    let mut locked = false;
    let (entries, digest) = index::read(&mut file, single, 64 * 1024 * 1024, |_, _| {
        locked = true;
        anyhow::bail!("protected archive")
    })
    .map_err(|_| {
        if locked {
            E_ACCESSDENIED
        } else {
            HRESULT::from_win32(ERROR_FILE_CORRUPT.0)
        }
    })?;
    if single && (entries.is_empty() || entries.iter().any(|e| e.owner != entries[0].owner)) {
        return Err(E_INVALIDARG.into());
    }
    Ok((file, entries, digest, single))
}

pub fn load(path: &Path) -> Result<(Vec<Item>, Source)> {
    let (_, entries, digest, single) = read(path)?;
    let mut tree = vec![Item::default()];
    for (index, entry) in entries.into_iter().enumerate() {
        let mut id = 0;
        for part in (!single)
            .then_some(entry.owner.as_str())
            .into_iter()
            .chain(entry.path.split('/'))
        {
            id = if let Some(&child) = tree[id].children.get(part) {
                child
            } else {
                let child = tree.len();
                tree[id].children.insert(part.into(), child);
                tree.push(Item {
                    name: part.into(),
                    parent: id,
                    ..Default::default()
                });
                child
            };
        }
        tree[id].file = Some(Member {
            index,
            size: entry.size,
        });
    }
    Ok((
        tree,
        Source {
            path: path.to_owned(),
            digest,
        },
    ))
}

// An ITEMIDLIST is a sequence of byte-counted records and a zero u16.
// Store names so absolute IDs survive reopening the archive in another order.
// All IDs arriving from the shell must resolve against the validated tree.
pub struct Pidl(pub *mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}
impl Pidl {
    pub fn owned(ptr: *mut ITEMIDLIST) -> Result<Self> {
        if ptr.is_null() {
            Err(E_OUTOFMEMORY.into())
        } else {
            Ok(Self(ptr))
        }
    }
    pub fn encode<'a>(names: impl Iterator<Item = &'a str>) -> Result<*mut ITEMIDLIST> {
        let mut bytes = Vec::new();
        for name in names {
            bytes.extend_from_slice(&((name.len() + 4) as u16).to_le_bytes());
            bytes.extend_from_slice(b"WE");
            bytes.extend_from_slice(name.as_bytes());
        }
        bytes.extend_from_slice(&[0, 0]);
        unsafe {
            let ptr = CoTaskMemAlloc(bytes.len()).cast::<u8>();
            if ptr.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            ptr.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            Ok(ptr.cast())
        }
    }
}

pub unsafe fn resolve(tree: &[Item], mut id: usize, pidl: *const ITEMIDLIST) -> Result<usize> {
    if pidl.is_null() {
        return Err(E_INVALIDARG.into());
    }
    let mut ptr = pidl.cast::<u8>();
    loop {
        let len = unsafe { ptr.cast::<u16>().read_unaligned() } as usize;
        if len == 0 {
            return Ok(id);
        }
        if !(5..=4100).contains(&len) {
            return Err(E_INVALIDARG.into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr.add(2), len - 2) };
        let name = std::str::from_utf8(bytes.strip_prefix(b"WE").ok_or(E_INVALIDARG)?)
            .map_err(|_| E_INVALIDARG)?;
        id = *tree[id].children.get(name).ok_or(E_INVALIDARG)?;
        ptr = unsafe { ptr.add(len) };
    }
}

#[implement(IEnumIDList)]
pub struct Items {
    tree: Rc<Vec<Item>>,
    ids: Rc<Vec<usize>>,
    pos: Cell<usize>,
    _lifetime: Lifetime,
}
impl Items {
    pub fn enumerate(tree: Rc<Vec<Item>>, parent: usize, flags: u32) -> IEnumIDList {
        let ids = tree[parent]
            .children
            .values()
            .copied()
            .filter(|&id| {
                let mask = if tree[id].file.is_some() {
                    SHCONTF_NONFOLDERS
                } else {
                    SHCONTF_FOLDERS
                };
                flags & mask.0 as u32 != 0
            })
            .collect();
        Self {
            tree,
            ids: Rc::new(ids),
            pos: Cell::new(0),
            _lifetime: Lifetime::new(),
        }
        .into()
    }
}
impl IEnumIDList_Impl for Items_Impl {
    fn Next(&self, count: u32, out: *mut *mut ITEMIDLIST, fetched: *mut u32) -> HRESULT {
        if out.is_null() || (fetched.is_null() && count != 1) {
            return E_POINTER;
        }
        let start = self.pos.get();
        let n = (count as usize).min(self.ids.len() - start);
        unsafe {
            if !fetched.is_null() {
                fetched.write(0);
            }
            for i in 0..n {
                let name = self.tree[self.ids[start + i]].name.as_str();
                match Pidl::encode(std::iter::once(name)) {
                    Ok(ptr) => out.add(i).write(ptr),
                    Err(err) => {
                        for j in 0..i {
                            drop(Pidl(out.add(j).replace(null_mut())));
                        }
                        return err.code();
                    }
                }
            }
            if !fetched.is_null() {
                fetched.write(n as u32);
            }
        }
        self.Skip(count)
    }
    fn Skip(&self, count: u32) -> HRESULT {
        let end = self.pos.get().saturating_add(count as usize);
        self.pos.set(end.min(self.ids.len()));
        if end > self.ids.len() { S_FALSE } else { S_OK }
    }
    fn Reset(&self) -> HRESULT {
        self.pos.set(0);
        S_OK
    }
    fn Clone(&self, out: *mut Option<IEnumIDList>) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        let other = Items {
            tree: self.tree.clone(),
            ids: self.ids.clone(),
            pos: self.pos.clone(),
            _lifetime: Lifetime::new(),
        };
        unsafe { out.write(Some(other.into())) };
        S_OK
    }
}
