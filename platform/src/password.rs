use anyhow::Result;
#[cfg(not(target_vendor = "uwp"))]
use anyhow::{Context, ensure};
use std::sync::Arc;
#[cfg(not(target_vendor = "uwp"))]
use zeroize::Zeroizing;
#[derive(Debug, thiserror::Error)]
#[error("password entry cancelled")]
pub struct PasswordCancelled;
/// Capture the native owner on the event-loop thread and keep it alive while a dialog is open.
pub struct PromptWindow {
    _window: Arc<winit::window::Window>,
    #[cfg(all(windows, not(target_vendor = "uwp")))]
    hwnd: std::num::NonZeroIsize,
}
impl PromptWindow {
    pub fn new(window: Arc<winit::window::Window>) -> Result<Self> {
        #[cfg(all(windows, not(target_vendor = "uwp")))]
        let hwnd = {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let RawWindowHandle::Win32(raw) = window.window_handle()?.as_raw() else {
                anyhow::bail!("expected Windows game window");
            };
            raw.hwnd
        };
        Ok(Self {
            _window: window,
            #[cfg(all(windows, not(target_vendor = "uwp")))]
            hwnd,
        })
    }
}
#[cfg(all(windows, not(target_vendor = "uwp")))]
pub fn prompt_password(message: &str, window: Option<&PromptWindow>) -> Result<String> {
    use windows::{
        Win32::Security::Credentials::*,
        core::{PCWSTR, w},
    };
    let message: Vec<u16> = message.encode_utf16().chain([0]).collect();
    let owner = window.map(|w| windows::Win32::Foundation::HWND(w.hwnd.get() as _));
    let ui = CREDUI_INFOW {
        hwndParent: owner.unwrap_or_default(),
        cbSize: std::mem::size_of::<CREDUI_INFOW>() as u32,
        pszCaptionText: w!("Whatever game build"),
        pszMessageText: PCWSTR(message.as_ptr()),
        ..Default::default()
    };
    let mut name = [0u16; 514];
    for (out, ch) in name.iter_mut().zip("Game build".encode_utf16()) {
        *out = ch;
    }
    let mut pass = Zeroizing::new([0u16; 257]);
    // All buffers live until this synchronous call returns. Never save credentials.
    let result = unsafe {
        CredUIPromptForCredentialsW(
            Some(&ui),
            w!("Whatever game build"),
            None,
            0,
            &mut name,
            &mut pass[..],
            None,
            CREDUI_FLAGS_GENERIC_CREDENTIALS
                | CREDUI_FLAGS_ALWAYS_SHOW_UI
                | CREDUI_FLAGS_DO_NOT_PERSIST
                | CREDUI_FLAGS_KEEP_USERNAME,
        )
    };
    if result.0 == 1223 {
        return Err(PasswordCancelled.into());
    }
    ensure!(
        result.0 == 0,
        "could not open password dialog (Windows error {})",
        result.0
    );
    let len = pass
        .iter()
        .position(|&x| x == 0)
        .context("invalid password response")?;
    Ok(String::from_utf16(&pass[..len])?)
}

#[cfg(not(windows))]
pub fn prompt_password(message: &str, _window: Option<&PromptWindow>) -> Result<String> {
    use std::process::Command;
    #[cfg(target_os="macos")]
    let output = Command::new("/usr/bin/osascript").args(["-e", "on run argv", "-e",
        "text returned of (display dialog (item 1 of argv) default answer \"\" with hidden answer with title \"Whatever game build\")", "-e", "end run", "--", message]).output();
    #[cfg(not(target_os = "macos"))]
    let output = Command::new("zenity")
        .args([
            "--entry",
            "--hide-text",
            "--title=Whatever game build",
            "--text",
            message,
        ])
        .output()
        .or_else(|e| {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e);
            }
            Command::new("kdialog")
                .args(["--title", "Whatever game build", "--password", message])
                .output()
        });
    let output = output.context(
        "no password dialog available; use --password-stdin with a pipe for headless use",
    )?;
    #[cfg(target_os = "macos")]
    if !output.status.success() && String::from_utf8_lossy(&output.stderr).contains("(-128)") {
        return Err(PasswordCancelled.into());
    }
    #[cfg(not(target_os = "macos"))]
    if output.status.code() == Some(1) && output.stderr.is_empty() {
        return Err(PasswordCancelled.into());
    }
    ensure!(
        output.status.success(),
        "password entry cancelled or no display available; headless users can use --password-stdin"
    );
    let bytes = Zeroizing::new(output.stdout);
    let value = std::str::from_utf8(&bytes)?;
    Ok(value.strip_suffix('\n').unwrap_or(value).to_owned())
}

#[cfg(target_vendor = "uwp")]
pub fn prompt_password(_: &str, _: Option<&PromptWindow>) -> Result<String> {
    anyhow::bail!("Xbox passwords are supplied by the host")
}
