//! Open one verified member on a Shell STA. No paths inside the archive are
//! passed to the OS, and the archive itself is only ever opened for reading.
use super::{
    Lifetime,
    items::{self, Source},
};
use anyhow::{Context, ensure};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        System::Com::CoCreateGuid,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Open,
    Choose,
    Text,
}

struct Job {
    hwnd: HWND,
    source: Source,
    index: usize,
    action: Action,
    _lifetime: Lifetime,
}

pub fn start(hwnd: HWND, source: Source, index: usize, action: Action) -> Result<()> {
    let ptr = Box::into_raw(Box::new(Job {
        hwnd,
        source,
        index,
        action,
        _lifetime: Lifetime::new(),
    }));
    unsafe {
        // SHCreateThread also holds a reference to the DLL until the callback exits.
        let result = SHCreateThread(
            Some(worker),
            Some(ptr.cast()),
            (CTF_COINIT_STA | CTF_PROCESS_REF) as u32,
            None,
        );
        if result.is_err() {
            drop(Box::from_raw(ptr));
        }
        result
    }
}

unsafe extern "system" fn worker(ptr: *mut c_void) -> u32 {
    let job = unsafe { Box::from_raw(ptr.cast::<Job>()) };
    let root = std::env::temp_dir().join("Whatever Archive Views");
    if let Err(error) = prepare(&root, &job.source, job.index, job.action)
        .and_then(|path| launch(job.hwnd, &path, job.action).map_err(Into::into))
    {
        let message = HSTRING::from(format!("Could not open this archive file.\n\n{error:#}"));
        unsafe {
            MessageBoxW(
                job.hwnd,
                &message,
                w!("Whatever Archive"),
                MB_ICONERROR | MB_OK,
            );
        }
    }
    0
}

fn launch(hwnd: HWND, path: &Path, action: Action) -> Result<()> {
    let filename = HSTRING::from(path);
    let file = PCWSTR(filename.as_ptr());
    unsafe {
        if action != Action::Choose {
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                hwnd,
                fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: w!("open"),
                lpFile: file,
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            match ShellExecuteExW(&mut info) {
                Err(e)
                    if e.code() == HRESULT::from_win32(ERROR_NO_ASSOCIATION.0)
                        || info.hInstApp.0 as usize == SE_ERR_NOASSOC as usize => {}
                other => return other,
            }
        }
        match SHOpenWithDialog(
            hwnd,
            &OPENASINFO {
                pcszFile: file,
                pcszClass: PCWSTR::null(),
                oaifInFlags: OAIF_EXEC | OAIF_HIDE_REGISTRATION,
            },
        ) {
            Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(()),
            other => other,
        }
    }
}

fn as_text(name: &str, action: Action) -> bool {
    let ext = Path::new(name)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    // Never dispatch an executable, link or script to its default handler.
    (action == Action::Text && ext != "txt")
        || matches!(
            ext.as_str(),
            "exe"
                | "com"
                | "scr"
                | "msi"
                | "bat"
                | "cmd"
                | "ps1"
                | "vbs"
                | "js"
                | "jse"
                | "hta"
                | "lnk"
                | "url"
                | "reg"
                | "cpl"
                | "dll"
                | "pif"
                | "wsf"
                | "scf"
                | "appref-ms"
                | "jar"
                | "py"
                | "sh"
        )
        || unsafe { AssocIsDangerous(&HSTRING::from(format!(".{ext}"))).as_bool() }
}

pub fn prepare(
    root: &Path,
    source: &Source,
    index: usize,
    action: Action,
) -> anyhow::Result<PathBuf> {
    let (mut file, entries, digest, _) = items::read(&source.path)?;
    ensure!(
        digest == source.digest,
        "Archive changed. Reopen it in Explorer."
    );
    let entry = entries.get(index).context("Missing archive member")?;
    // The shared index reader has already rejected traversal, ADS and device names.
    let name = entry.path.rsplit('/').next().context("Missing filename")?;
    fs::create_dir_all(root)?;
    ensure!(
        ordinary(&fs::symlink_metadata(root)?),
        "Invalid preview directory"
    );
    purge(root, Duration::from_secs(86400));
    let dir = root.join(format!("{:?}", unsafe { CoCreateGuid()? }));
    fs::create_dir(&dir)?;
    let path = dir.join(if as_text(name, action) {
        format!("{name}.txt")
    } else {
        name.to_owned()
    });
    let result = (|| -> anyhow::Result<()> {
        let mut output = File::create_new(&path)?;
        entry.copy_to(&mut output, |c| {
            file.seek(SeekFrom::Start(c.offset))?;
            let mut data = vec![0; c.stored as usize];
            file.read_exact(&mut data)?;
            Ok(data)
        })?;
        output.flush()?;
        // Carry over Windows' download-zone marking when present.
        let mut zone = source.path.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        match File::open(zone) {
            Ok(zone) => {
                let mut stream = path.as_os_str().to_owned();
                stream.push(":Zone.Identifier");
                std::io::copy(&mut zone.take(65536), &mut File::create_new(stream)?)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut permissions = output.metadata()?.permissions();
        permissions.set_readonly(true);
        output.set_permissions(permissions)?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
        return Err(e);
    }
    Ok(path)
}

fn ordinary(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
}

// Associated applications may outlive Explorer. Only retire old, single-file
// previews, never recurse into directories or follow a reparse point.
pub(super) fn purge(root: &Path, max_age: Duration) {
    let Ok(dirs) = fs::read_dir(root) else { return };
    for dir in dirs.flatten() {
        let name = dir.file_name();
        let name = name.to_string_lossy();
        if name.len() != 36 || !name.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
            continue;
        }
        let Ok(meta) = dir.metadata() else { continue };
        if !ordinary(&meta) || !meta.is_dir() {
            continue;
        }
        let Ok(mut files) = fs::read_dir(dir.path()) else {
            continue;
        };
        let Some(Ok(file)) = files.next() else {
            continue;
        };
        let Ok(meta) = file.metadata() else { continue };
        if files.next().is_some()
            || !ordinary(&meta)
            || !meta.is_file()
            || !meta.permissions().readonly()
            || !meta
                .created()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age >= max_age)
        {
            continue;
        }
        let mut permissions = meta.permissions();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "Windows-only DLL, clear FILE_ATTRIBUTE_READONLY to delete the preview"
        )]
        permissions.set_readonly(false);
        if fs::set_permissions(file.path(), permissions).is_ok() {
            if fs::remove_file(file.path()).is_ok() {
                let _ = fs::remove_dir(dir.path());
            } else {
                let _ = fs::set_permissions(file.path(), meta.permissions());
            }
        }
    }
}
