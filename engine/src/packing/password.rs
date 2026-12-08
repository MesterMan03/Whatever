use anyhow::{Context, Result, ensure};
use std::{
    fmt,
    io::{BufRead, IsTerminal, Read},
    sync::Arc,
};
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
#[error("this build requires a pack password")]
pub struct PasswordRequired;
#[derive(Debug, thiserror::Error)]
#[error("password entry cancelled")]
pub struct PasswordCancelled;
#[derive(Debug, thiserror::Error)]
#[error("incorrect pack password or damaged encrypted data")]
pub struct UnlockFailed;

/// Capture the native owner on the event-loop thread and keep it alive while a dialog is open.
pub struct PromptWindow {
    _window: Arc<winit::window::Window>,
    #[cfg(windows)]
    hwnd: std::num::NonZeroIsize,
}
impl PromptWindow {
    pub(crate) fn new(window: Arc<winit::window::Window>) -> Result<Self> {
        #[cfg(windows)]
        let hwnd = {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let RawWindowHandle::Win32(raw) = window.window_handle()?.as_raw() else {
                anyhow::bail!("expected Windows game window");
            };
            raw.hwnd
        };
        Ok(Self {
            _window: window,
            #[cfg(windows)]
            hwnd,
        })
    }
}
#[derive(Clone)]
pub struct PackPassword(Arc<Zeroizing<String>>);
impl fmt::Debug for PackPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}
impl PackPassword {
    pub fn new(value: String) -> Result<Self> {
        let value = Zeroizing::new(value);
        ensure!(
            !value.is_empty()
                && value.encode_utf16().count() <= 256
                && !value.contains(['\0', '\r', '\n']),
            "use a non-empty single-line password of up to 256 UTF-16 code units"
        );
        Ok(Self(Arc::new(value)))
    }
    pub(super) fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn from_stdin() -> Result<Self> {
        let stdin = std::io::stdin();
        ensure!(
            !stdin.is_terminal(),
            "pipe a password on stdin or omit --password-stdin for a masked prompt"
        );
        let mut line = Zeroizing::new(Vec::new());
        stdin.lock().take(1026).read_until(b'\n', &mut line)?;
        if line.last() == Some(&b'\n') {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        Self::new(std::str::from_utf8(&line)?.to_owned())
    }
    pub fn prompt(retry: bool) -> Result<Self> {
        Self::prompt_for_window(retry, None)
    }
    pub fn prompt_for_window(retry: bool, window: Option<&PromptWindow>) -> Result<Self> {
        let message = if retry {
            "Incorrect password or damaged pack. Try again, or cancel."
        } else {
            "Enter the password for this game build."
        };
        if use_dialog(
            cfg!(windows) && std::env::var_os("WHATEVER_DESKTOP_LAUNCH").is_some(),
            std::io::stdin().is_terminal(),
        ) {
            return desktop_dialog(message, window);
        }
        request(message)
    }
    pub fn for_build(stdin: bool) -> Result<Self> {
        Self::choose(stdin, request)
    }
    pub fn for_editor_build() -> Result<Self> {
        Self::choose(false, dialog)
    }
    fn choose(stdin: bool, request: fn(&str) -> Result<Self>) -> Result<Self> {
        if stdin {
            return Self::from_stdin();
        }
        let first = request("Choose a password for this game build.")?;
        let second = request("Confirm the password for this game build.")?;
        ensure!(first.bytes() == second.bytes(), "passwords do not match");
        Ok(first)
    }
}

fn use_dialog(desktop_launch: bool, terminal: bool) -> bool {
    desktop_launch || !terminal
}

fn request(message: &str) -> Result<PackPassword> {
    if std::io::stdin().is_terminal() {
        return PackPassword::new(rpassword::prompt_password(format!("{message} "))?);
    }
    dialog(message)
}

fn dialog(message: &str) -> Result<PackPassword> {
    desktop_dialog(message, None)
}

#[cfg(windows)]
fn desktop_dialog(message: &str, window: Option<&PromptWindow>) -> Result<PackPassword> {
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
    PackPassword::new(String::from_utf16(&pass[..len])?)
}

#[cfg(not(windows))]
fn desktop_dialog(message: &str, _window: Option<&PromptWindow>) -> Result<PackPassword> {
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
    PackPassword::new(value.strip_suffix('\n').unwrap_or(value).to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn branded_launch_never_reads_from_a_hidden_console() {
        assert!(super::use_dialog(true, true));
        assert!(super::use_dialog(true, false));
        assert!(super::use_dialog(false, false));
        assert!(!super::use_dialog(false, true));
    }
}
