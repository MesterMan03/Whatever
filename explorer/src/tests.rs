use super::{items::Pidl, *};
use anyhow::Context;
use sha2::{Digest, Sha256};
use std::fs;
use windows::Win32::{
    Storage::EnhancedStorage::PKEY_Size,
    System::SystemServices::*,
    UI::Shell::{Common::*, *},
};
use windows::Win32::{System::Ole::*, UI::WindowsAndMessaging::*};

fn archive(json: &str) -> Vec<u8> {
    let mut bytes = vec![0; 64];
    bytes[..5].copy_from_slice(b"WPAK\x01");
    bytes[8..16].copy_from_slice(&64u64.to_le_bytes());
    bytes[16..24].copy_from_slice(&(json.len() as u64).to_le_bytes());
    bytes[24..56].copy_from_slice(&Sha256::digest(json.as_bytes()));
    bytes.extend_from_slice(json.as_bytes());
    bytes
}

#[test]
fn rejects_bad_or_protected_indices() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join(format!("invalid-{}.wpak", std::process::id()));
    for name in ["../secret", "CON", "NUL .txt", "mod.toml", "a//b"] {
        fs::write(
            &path,
            archive(&format!(
                r#"[{{"owner":"game","path":"{name}","size":0,"chunks":[]}}]"#
            )),
        )?;
        assert!(items::load(&path).is_err());
    }
    let conflicting = archive(
        r#"[{"owner":"game","path":"A/a","size":0,"chunks":[]},
        {"owner":"game","path":"a/b","size":0,"chunks":[]}]"#,
    );
    fs::write(&path, conflicting)?;
    assert!(items::load(&path).is_err());
    let mut data = archive("[]");
    data[24] ^= 1;
    fs::write(&path, &data)?;
    assert!(items::load(&path).is_err());
    data[4] = 2;
    data[24..64].fill(0);
    fs::write(&path, data)?;
    assert_eq!(
        items::load(&path).err().map(|e| e.code()),
        Some(E_ACCESSDENIED)
    );
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn browses_with_the_windows_shell_interfaces() -> anyhow::Result<()> {
    unsafe {
        OleInitialize(None)?;
        let mut raw = null_mut();
        DllGetClassObject(&CLSID, &IClassFactory::IID, &mut raw).ok()?;
        let factory = IClassFactory::from_raw(raw);
        assert_eq!(DllCanUnloadNow(), S_FALSE);
        for (ext, first, dir) in [
            ("wpak", "other", "test\\assets"),
            ("WMOD", "assets", "assets"),
        ] {
            let path =
                std::env::temp_dir().join(format!("Explorer test {}.{ext}", std::process::id()));
            let extra = if ext == "wpak" {
                r#"{"owner":"other","path":"readme","size":0,"chunks":[]}"#
            } else {
                r#"{"owner":"test","path":"mod.toml","size":0,"chunks":[]}"#
            };
            let payload = b"Sample data for a Windows drop. ".repeat(4800);
            let mut bytes = archive(&format!(
                r#"[{{"owner":"test","path":"assets/café.txt","size":0,"chunks":[]}},
                {{"owner":"test","path":"assets/nested/data.bin","size":{n},"chunks":[{{"offset":64,"stored":{n},"raw":{n},"deflated":false,"sha256":"{hash}"}}]}}, {extra}]"#,
                n = payload.len(),
                hash = index::digest(&payload)
            ));
            bytes[8..16].copy_from_slice(&(64 + payload.len() as u64).to_le_bytes());
            bytes.splice(64..64, payload.iter().copied());
            fs::write(&path, &bytes)?;
            let mut absolute = null_mut();
            SHParseDisplayName(
                &HSTRING::from(path.as_os_str()),
                None,
                &mut absolute,
                0,
                None,
            )?;
            let absolute = Pidl::owned(absolute)?;
            let root: IShellFolder = factory.CreateInstance(None)?;
            root.cast::<IPersistFolder>()?
                .Initialize(absolute.0)
                .context("initialize")?;
            let _view: IShellView = root.CreateViewObject(HWND::default()).context("view")?;
            let mut children = None;
            root.EnumObjects(HWND::default(), SHCONTF_FOLDERS.0 as u32, &mut children)
                .ok()?;
            let children = children.ok_or(Error::from(E_FAIL))?;
            let mut ids = [null_mut(); 3];
            let mut fetched = 0;
            assert_eq!(children.Next(&mut ids, Some(&mut fetched)), S_FALSE);
            assert_eq!(fetched, if ext == "wpak" { 2 } else { 1 });
            let kids = ids
                .into_iter()
                .take(fetched as usize)
                .map(Pidl)
                .collect::<Vec<_>>();
            let mut name = STRRET::default();
            root.GetDisplayNameOf(kids[0].0, SHGDN_INFOLDER, &mut name)?;
            let value = name.Anonymous.pOleStr;
            assert_eq!(value.to_string()?, first);
            CoTaskMemFree(Some(value.0.cast()));
            let _icon: IExtractIconW = root
                .GetUIObjectOf(HWND::default(), &[kids[0].0], None)
                .context("icon")?;
            let menu: IContextMenu = root
                .GetUIObjectOf(HWND::default(), &[kids[0].0], None)
                .context("context menu")?;
            let popup = CreatePopupMenu()?;
            let result =
                (menu.vtable().QueryContextMenu)(menu.as_raw(), popup, 0, 42, 99, CMF_DEFAULTONLY);
            let default_command = GetMenuDefaultItem(popup, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0));
            DestroyMenu(popup)?;
            assert_eq!(result, HRESULT(1));
            assert_eq!(default_command, 42);
            let mut folder = null_mut();
            root.ParseDisplayName(
                HWND::default(),
                None,
                &HSTRING::from(dir),
                None,
                &mut folder,
                null_mut(),
            )?;
            let folder = Pidl(folder);
            root.GetDisplayNameOf(folder.0, SHGDN_FORPARSING, &mut name)?;
            let full = name.Anonymous.pOleStr;
            let parsed = full.to_string()?;
            CoTaskMemFree(Some(full.0.cast()));
            // Explorer expands 8.3 aliases in TEMP on Windows runners. Only the
            // archive itself exists on disk. Check the virtual suffix verbatim.
            let archive_path = parsed
                .strip_suffix(&format!("\\{dir}"))
                .context("wrong virtual folder path")?;
            assert_eq!(fs::canonicalize(archive_path)?, path.canonicalize()?);
            let assets: IShellFolder2 = root.BindToObject(folder.0, None).context("bind")?;
            let _current = Pidl(
                assets
                    .cast::<IPersistFolder2>()?
                    .GetCurFolder()
                    .context("current")?,
            );
            let mut file = null_mut();
            let mut attrs = u32::MAX;
            assets.ParseDisplayName(
                HWND::default(),
                None,
                w!("café.txt"),
                None,
                &mut file,
                &mut attrs,
            )?;
            let file = Pidl(file);
            assert_eq!(attrs, (SFGAO_READONLY | SFGAO_CANCOPY | SFGAO_STREAM).0);
            assert_eq!(u64::try_from(&assets.GetDetailsEx(file.0, &PKEY_Size)?)?, 0);
            let invalid = Pidl(Pidl::encode(std::iter::once(".."))?);
            assert!(
                assets
                    .GetDisplayNameOf(invalid.0, SHGDN_INFOLDER, &mut name)
                    .is_err()
            );
            assert!(
                assets
                    .BindToObject::<_, IShellFolder>(file.0, None)
                    .is_err()
            );
            let menu: IContextMenu = assets.GetUIObjectOf(HWND::default(), &[file.0], None)?;
            let popup = CreatePopupMenu()?;
            let result = (menu.vtable().QueryContextMenu)(menu.as_raw(), popup, 0, 20, 99, 0);
            assert_eq!(result, HRESULT(5));
            assert_eq!(
                GetMenuDefaultItem(popup, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0)),
                20
            );
            DestroyMenu(popup)?;
            for (id, name) in ["open", "openwith", "openastext", "copy", "copyto"]
                .iter()
                .enumerate()
            {
                let mut buf = [0u8; 32];
                menu.GetCommandString(id, GCS_VERBA, None, PSTR(buf.as_mut_ptr()), 32)?;
                assert_eq!(PCSTR(buf.as_ptr()).to_string()?, *name);
            }
            let icon: IExtractIconW = assets.GetUIObjectOf(HWND::default(), &[file.0], None)?;
            let mut key = [0u16; 260];
            let (mut slot, mut flags) = (0, 0);
            icon.GetIconLocation(0, &mut key, &mut slot, &mut flags)?;
            let name = PCWSTR(key.as_ptr());
            assert!(name.to_string()?.ends_with(".txt"));
            let (mut large, mut small) = (HICON::default(), HICON::default());
            icon.Extract(name, 0, Some(&mut large), Some(&mut small), 32 | (16 << 16))?;
            DestroyIcon(large)?;
            DestroyIcon(small)?;
            let sub = Pidl(Pidl::encode(std::iter::once("nested"))?);
            let selected = [sub.0.cast_const(), file.0.cast_const()];
            let mut attrs = u32::MAX;
            assets.GetAttributesOf(&selected, &mut attrs)?;
            assert_eq!(attrs, (SFGAO_CANCOPY | SFGAO_READONLY).0);
            assert!(
                assets
                    .CreateViewObject::<_, IDropTarget>(HWND::default())
                    .is_err()
            );
            let multi: IContextMenu = assets.GetUIObjectOf(HWND::default(), &selected, None)?;
            let mut buf = [0u8; 32];
            multi.GetCommandString(0, GCS_VERBA, None, PSTR(buf.as_mut_ptr()), 32)?;
            assert_eq!(PCSTR(buf.as_ptr()).to_string()?, "copy");
            for verb in [
                s!("cut"),
                s!("delete"),
                s!("rename"),
                s!("paste"),
                s!("move"),
            ] {
                let cmd = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    lpVerb: verb,
                    ..Default::default()
                };
                assert!(multi.InvokeCommand(&cmd).is_err());
            }
            let stream: IStream = assets.BindToStorage(file.0, None)?;
            assert!(stream.SetSize(2).is_err());
            assert_eq!(
                stream.Write(payload.as_ptr().cast(), 1, None),
                STG_E_ACCESSDENIED
            );
            let data: IDataObject = assets.GetUIObjectOf(HWND::default(), &selected, None)?;
            // Content streams use an independent cursor and can never be written.
            let fmt = FORMATETC {
                cfFormat: windows::Win32::System::DataExchange::RegisterClipboardFormatW(
                    CFSTR_FILECONTENTS,
                ) as u16,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: 1,
                tymed: TYMED_ISTREAM.0 as u32,
                ..Default::default()
            };
            let mut medium = data.GetData(&fmt)?;
            let stream = medium.u.pstm.as_ref().context("missing contents")?;
            stream.Seek(-4, STREAM_SEEK_END, None)?;
            let cloned = stream.Clone()?;
            let mut buf = [0u8; 8];
            let mut read = 0;
            assert_eq!(
                cloned.Read(buf.as_mut_ptr().cast(), 8, Some(&mut read)),
                S_FALSE
            );
            assert_eq!(read, 4);
            assert_eq!(&buf[..4], &payload[payload.len() - 4..]);
            assert_eq!(stream.Read(buf.as_mut_ptr().cast(), 4, None), S_OK);
            assert_eq!(
                stream.Write(buf.as_ptr().cast(), 1, None),
                STG_E_ACCESSDENIED
            );
            ReleaseStgMedium(&mut medium);
            assert!(data.GetData(&FORMATETC { lindex: 99, ..fmt }).is_err());
            assert!(data.GetData(&FORMATETC { lindex: 0, ..fmt }).is_err());
            assert!(
                data.GetData(&FORMATETC {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    ..fmt
                })
                .is_err()
            );
            let dest = std::env::temp_dir().join(format!("Drop-{:?}", CoCreateGuid()?));
            fs::create_dir(&dest)?;
            let mut destid = null_mut();
            SHParseDisplayName(&HSTRING::from(dest.as_path()), None, &mut destid, 0, None)?;
            let destid = Pidl::owned(destid)?;
            transfer::drop_into(HWND::default(), &destid, &data)?;
            assert_eq!(
                fs::read(dest.join("nested/data.bin")).context("dropped folder")?,
                payload
            );
            assert!(
                fs::read(dest.join("café.txt"))
                    .context("dropped file")?
                    .is_empty()
            );
            fs::remove_file(dest.join("nested/data.bin"))?;
            fs::remove_dir(dest.join("nested"))?;
            fs::remove_file(dest.join("café.txt"))?;
            fs::remove_dir(dest)?;
            assert_eq!(fs::read(&path)?, bytes);
            fs::remove_file(path)?;
        }
        drop(factory);
        OleUninitialize();
        assert_eq!(DllCanUnloadNow(), S_OK);
    }
    Ok(())
}

#[test]
fn previews_only_verified_members() -> anyhow::Result<()> {
    use preview::{Action, prepare};
    use std::io::Write;
    let root = std::env::temp_dir().join(format!("preview-{:?}", unsafe { CoCreateGuid()? }));
    fs::create_dir(&root)?;
    let temp = root.join("views");
    let payload = b"export const active = true;\n".repeat(100);
    for (ext, compressed) in [("wpak", true), ("wmod", false)] {
        let path = root.join(format!("test.{ext}"));
        let data = if compressed {
            let mut enc =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(&payload)?;
            enc.finish()?
        } else {
            payload.clone()
        };
        let json = serde_json::json!([
            {"owner":"game","path":"scripts/index.ts","size":payload.len(),"chunks":[
                {"offset":64,"stored":data.len(),"raw":payload.len(),"deflated":compressed,"sha256":index::digest(&payload)}
            ]},
            {"owner":"game","path":"danger.cmd","size":0,"chunks":[]}
        ]);
        let mut bytes = archive(&json.to_string());
        bytes[8..16].copy_from_slice(&(64 + data.len() as u64).to_le_bytes());
        bytes.splice(64..64, data);
        fs::write(&path, &bytes)?;
        let (_, source) = items::load(&path)?;
        let first = prepare(&temp, &source, 0, Action::Open)?;
        let mut copied = vec![0u8; payload.len()];
        unsafe {
            let stream = stream::Archive::open(&source)?.stream(0)?;
            assert_eq!(
                stream.Read(copied.as_mut_ptr().cast(), copied.len() as u32, None),
                S_OK
            );
        }
        assert_eq!(copied, payload);
        let second = prepare(&temp, &source, 0, Action::Text)?;
        let third = prepare(&temp, &source, 1, Action::Open)?;
        assert_ne!(first.parent(), second.parent());
        assert_eq!(fs::read(&first)?, payload);
        assert_eq!(fs::read(&second)?, payload);
        assert!(second.ends_with("index.ts.txt"));
        assert!(third.ends_with("danger.cmd.txt"));
        assert_eq!(fs::read(&path)?, bytes);
        for copy in [first, second, third] {
            assert!(copy.metadata()?.permissions().readonly());
        }
        preview::purge(&temp, std::time::Duration::ZERO);
        assert_eq!(fs::read_dir(&temp)?.count(), 0);
        bytes[64] ^= 0xff;
        fs::write(&path, bytes)?;
        unsafe {
            let stream = stream::Archive::open(&source)?.stream(0)?;
            assert_eq!(
                stream.Read(copied.as_mut_ptr().cast(), copied.len() as u32, None),
                STG_E_READFAULT
            );
        }
        assert!(prepare(&temp, &source, 0, Action::Open).is_err());
        fs::write(
            &path,
            archive(r#"[{"owner":"game","path":"other","size":0,"chunks":[]}]"#),
        )?;
        assert!(prepare(&temp, &source, 0, Action::Open).is_err());
        assert_eq!(fs::read_dir(&temp)?.count(), 0);
        fs::remove_file(path)?;
    }
    fs::remove_dir(temp)?;
    fs::remove_dir(root)?;
    Ok(())
}
