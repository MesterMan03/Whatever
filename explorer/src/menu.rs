//! Navigate virtual folders in place and preview files outside Explorer.
use super::{
    Lifetime,
    items::{Pidl, Source},
    preview::{self, Action},
    transfer,
};
use std::{cell::RefCell, ffi::c_void, ptr::null_mut};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::IDataObject, Ole::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub enum Target {
    Multiple,
    Folder(Pidl),
    File(Source, usize),
}

impl Target {
    fn commands(&self) -> &'static [(&'static str, PCWSTR)] {
        const COPY: (&str, PCWSTR) = ("copy", w!("&Copy\tCtrl+C"));
        const TO: (&str, PCWSTR) = ("copyto", w!("Copy to &folder…"));
        const FOLDER: &[(&str, PCWSTR)] = &[("open", w!("&Open")), COPY, TO];
        const FILE: &[(&str, PCWSTR)] = &[
            ("open", w!("&Open (read-only)")),
            ("openwith", w!("Open &with…")),
            ("openastext", w!("Open as &text")),
            COPY,
            TO,
        ];
        match self {
            Self::Folder(_) => FOLDER,
            Self::Multiple => &[COPY, TO],
            Self::File(..) => FILE,
        }
    }
}

#[implement(IContextMenu, IObjectWithSite)]
pub struct Open {
    target: Target,
    data: IDataObject,
    site: RefCell<Option<IUnknown>>,
    _lifetime: Lifetime,
}
impl Open {
    pub fn menu(target: Target, data: IDataObject) -> IContextMenu {
        Self {
            target,
            data,
            site: RefCell::default(),
            _lifetime: Lifetime::new(),
        }
        .into()
    }
}

impl IObjectWithSite_Impl for Open_Impl {
    fn SetSite(&self, site: Option<&IUnknown>) -> Result<()> {
        self.site.replace(site.cloned());
        Ok(())
    }
    fn GetSite(&self, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        unsafe { out.write(null_mut()) };
        let site = self.site.borrow().clone().ok_or(E_FAIL)?;
        unsafe { site.query(iid, out).ok() }
    }
}
impl IContextMenu_Impl for Open_Impl {
    fn QueryContextMenu(
        &self,
        menu: HMENU,
        index: u32,
        first: u32,
        last: u32,
        flags: u32,
    ) -> Result<()> {
        if first > last {
            return Ok(());
        }
        let labels = self.target.commands();
        let multi = matches!(self.target, Target::Multiple);
        if multi && flags & CMF_DEFAULTONLY != 0 {
            return Ok(());
        }
        let count = if flags & CMF_DEFAULTONLY != 0 {
            1
        } else {
            labels.len().min((last - first) as usize + 1)
        };
        unsafe {
            for (i, label) in labels[..count].iter().enumerate() {
                InsertMenuW(
                    menu,
                    index + i as u32,
                    MF_BYPOSITION | MF_STRING,
                    first as usize + i,
                    label.1,
                )?;
            }
            if !multi && flags & CMF_NODEFAULT == 0 {
                SetMenuDefaultItem(menu, first, 0)?;
            }
        }
        // The binding maps Ok(()) to 0. QueryContextMenu must return a
        // successful HRESULT with the number of allocated IDs in its low word.
        Err(Error::from_hresult(HRESULT(count as i32)))
    }
    fn InvokeCommand(&self, info: *const CMINVOKECOMMANDINFO) -> Result<()> {
        unsafe {
            let cmd = info.as_ref().ok_or(E_POINTER)?;
            let verb = cmd.lpVerb.0 as usize;
            let id = if verb <= 0xffff {
                verb
            } else {
                let name = cmd.lpVerb.as_bytes();
                self.target
                    .commands()
                    .iter()
                    .position(|v| name.eq_ignore_ascii_case(v.0.as_bytes()))
                    .ok_or(E_INVALIDARG)?
            };
            match self.target.commands().get(id).ok_or(E_INVALIDARG)?.0 {
                "copy" => return OleSetClipboard(&self.data),
                "copyto" => return transfer::choose_destination(cmd.hwnd, &self.data),
                _ => {}
            }
            let folder = match &self.target {
                Target::File(source, index) => {
                    let action = match id {
                        0 => Action::Open,
                        1 => Action::Choose,
                        2 => Action::Text,
                        _ => return Err(E_INVALIDARG.into()),
                    };
                    return preview::start(cmd.hwnd, source.clone(), *index, action);
                }
                Target::Folder(folder) if id == 0 => folder,
                _ => return Err(E_INVALIDARG.into()),
            };
            let site = self.site.borrow().clone();
            if let Some(site) = site
                && let Ok(browser) =
                    IUnknown_QueryService::<_, IShellBrowser>(&site, &SID_STopLevelBrowser)
            {
                return browser.BrowseObject(folder.0, SBSP_ABSOLUTE | SBSP_SAMEBROWSER);
            }
            ShellExecuteExW(&mut SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                hwnd: cmd.hwnd,
                fMask: SEE_MASK_CLASSNAME | SEE_MASK_IDLIST,
                lpClass: w!("Folder"),
                lpVerb: w!("open"),
                lpIDList: folder.0.cast(),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            })
        }
    }
    fn GetCommandString(
        &self,
        id: usize,
        kind: u32,
        _: *const u32,
        out: PSTR,
        max: u32,
    ) -> Result<()> {
        let name = self.target.commands().get(id).ok_or(E_INVALIDARG)?.0;
        if matches!(kind, GCS_VALIDATEA | GCS_VALIDATEW) {
            return Ok(());
        }
        if out.is_null() || max as usize <= name.len() {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            match kind {
                GCS_VERBA => {
                    out.0.copy_from_nonoverlapping(name.as_ptr(), name.len());
                    out.0.add(name.len()).write(0);
                }
                GCS_VERBW => {
                    let wide = HSTRING::from(name);
                    out.0
                        .cast::<u16>()
                        .copy_from_nonoverlapping(wide.as_ptr(), wide.len() + 1);
                }
                _ => return Err(E_NOTIMPL.into()),
            }
        }
        Ok(())
    }
}
