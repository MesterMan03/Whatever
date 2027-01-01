//! Seekable, read-only Shell streams. Decode and verify at most one chunk at
//! a time, even when copying large packs to another drive.
use super::{Lifetime, index, items};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    fs::File,
    io::{Read, Seek, SeekFrom},
    rc::Rc,
};
use windows::{
    Win32::{Foundation::*, System::Com::*, UI::Shell::SHStrDupW},
    core::*,
};

pub struct Archive {
    file: RefCell<File>,
    entries: Vec<index::Entry>,
}

impl Archive {
    pub fn open(source: &items::Source) -> Result<Rc<Self>> {
        let (file, entries, digest, _) = items::read(&source.path)?;
        if digest != source.digest {
            return Err(STG_E_REVERTED.into());
        }
        Ok(Rc::new(Self {
            file: RefCell::new(file),
            entries,
        }))
    }

    pub fn stream(self: &Rc<Self>, index: usize) -> Result<IStream> {
        let entry = self.entries.get(index).ok_or(E_INVALIDARG)?;
        let mut end = 0;
        let ends = entry
            .chunks
            .iter()
            .map(|chunk| {
                end += u64::from(chunk.raw);
                end
            })
            .collect();
        Ok(MemberStream::create(self.clone(), index, Rc::new(ends), 0))
    }
}

#[implement(IStream)]
struct MemberStream {
    archive: Rc<Archive>,
    index: usize,
    ends: Rc<Vec<u64>>,
    position: Cell<u64>,
    cache: RefCell<(usize, Vec<u8>)>,
    _lifetime: Lifetime,
}

impl MemberStream {
    fn create(archive: Rc<Archive>, index: usize, ends: Rc<Vec<u64>>, pos: u64) -> IStream {
        Self {
            archive,
            index,
            ends,
            position: Cell::new(pos),
            cache: RefCell::new((usize::MAX, Vec::new())),
            _lifetime: Lifetime::new(),
        }
        .into()
    }
    fn entry(&self) -> &index::Entry {
        &self.archive.entries[self.index]
    }

    fn read_into(&self, mut dst: *mut u8, len: u32) -> Result<u32> {
        let entry = self.entry();
        let pos = self.position.get();
        let total = entry.size.saturating_sub(pos).min(u64::from(len)) as u32;
        let mut remaining = total as usize;
        let mut id = self.ends.partition_point(|&end| end <= pos);
        let mut cache = self.cache.borrow_mut();
        while remaining > 0 {
            let chunk = &entry.chunks[id];
            if cache.0 != id {
                let mut file = self.archive.file.borrow_mut();
                file.seek(SeekFrom::Start(chunk.offset))?;
                let mut data = vec![0; chunk.stored as usize];
                file.read_exact(&mut data)?;
                *cache = (id, entry.decode(chunk, data).map_err(|_| STG_E_READFAULT)?);
            }
            let start = self.ends[id] - u64::from(chunk.raw);
            let offset = (pos + u64::from(total) - remaining as u64 - start) as usize;
            let data = &cache.1[offset..];
            let n = remaining.min(data.len());
            unsafe {
                dst.copy_from_nonoverlapping(data.as_ptr(), n);
                dst = dst.add(n);
            }
            remaining -= n;
            id += 1;
        }
        self.position.set(pos + u64::from(total));
        Ok(total)
    }
}

impl ISequentialStream_Impl for MemberStream_Impl {
    fn Read(&self, ptr: *mut c_void, count: u32, read: *mut u32) -> HRESULT {
        if !read.is_null() {
            unsafe { read.write(0) }
        }
        if ptr.is_null() && count != 0 {
            return STG_E_INVALIDPOINTER;
        }
        match self.read_into(ptr.cast(), count) {
            Ok(n) => {
                if !read.is_null() {
                    unsafe { read.write(n) }
                }
                if n == count { S_OK } else { S_FALSE }
            }
            Err(e) => e.code(),
        }
    }
    fn Write(&self, _: *const c_void, _: u32, written: *mut u32) -> HRESULT {
        if !written.is_null() {
            unsafe { written.write(0) }
        }
        STG_E_ACCESSDENIED
    }
}
impl IStream_Impl for MemberStream_Impl {
    fn Seek(&self, offset: i64, origin: STREAM_SEEK, out: *mut u64) -> Result<()> {
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => self.position.get(),
            STREAM_SEEK_END => self.entry().size,
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        let pos = base
            .checked_add_signed(offset)
            .ok_or(STG_E_INVALIDFUNCTION)?;
        self.position.set(pos);
        if !out.is_null() {
            unsafe { out.write(pos) }
        }
        Ok(())
    }
    fn CopyTo(
        &self,
        dst: Option<&IStream>,
        count: u64,
        read: *mut u64,
        written: *mut u64,
    ) -> Result<()> {
        let dst = dst.ok_or(STG_E_INVALIDPOINTER)?;
        let mut buf = vec![0u8; 65536];
        let mut done = 0;
        unsafe {
            if !read.is_null() {
                read.write(0);
            }
            if !written.is_null() {
                written.write(0);
            }
            while done < count {
                let n = self.read_into(
                    buf.as_mut_ptr(),
                    (count - done).min(buf.len() as u64) as u32,
                )?;
                if n == 0 {
                    break;
                }
                if !read.is_null() {
                    read.write(done + u64::from(n));
                }
                let mut actual = 0;
                let hr = dst.Write(buf.as_ptr().cast(), n, Some(&mut actual));
                done += u64::from(actual);
                if !written.is_null() {
                    written.write(done);
                }
                hr.ok()?;
                if actual != n {
                    return Err(STG_E_WRITEFAULT.into());
                }
            }
        }
        Ok(())
    }
    fn Stat(&self, out: *mut STATSTG, flags: &STATFLAG) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        let entry = self.entry();
        let name = if flags.0 & STATFLAG_NONAME.0 == 0 {
            unsafe {
                SHStrDupW(&HSTRING::from(
                    entry.path.rsplit('/').next().ok_or(E_INVALIDARG)?,
                ))?
            }
        } else {
            PWSTR::null()
        };
        unsafe {
            out.write(STATSTG {
                pwcsName: name,
                r#type: STGTY_STREAM.0 as u32,
                cbSize: entry.size,
                grfMode: STGM_READ,
                ..Default::default()
            });
        }
        Ok(())
    }
    fn Clone(&self) -> Result<IStream> {
        Ok(MemberStream::create(
            self.archive.clone(),
            self.index,
            self.ends.clone(),
            self.position.get(),
        ))
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }
    fn Revert(&self) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }
}
