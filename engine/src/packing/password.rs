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
#[error("incorrect pack password or damaged encrypted data")]
pub struct UnlockFailed;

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
        request(if retry {
            "Incorrect password or damaged pack. Try again, or cancel."
        } else {
            "Enter the password for this game build."
        })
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

fn request(message: &str) -> Result<PackPassword> {
    if std::io::stdin().is_terminal() {
        return PackPassword::new(rpassword::prompt_password(format!("{message} "))?);
    }
    dialog(message)
}

#[cfg(windows)]
fn dialog(message: &str) -> Result<PackPassword> {
    use windows::{
        Win32::Security::Credentials::*,
        core::{PCWSTR, w},
    };
    let message: Vec<u16> = message.encode_utf16().chain([0]).collect();
    let ui = CREDUI_INFOW {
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
    ensure!(result.0 != 1223, "password entry cancelled");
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
fn dialog(message: &str) -> Result<PackPassword> {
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
    ensure!(
        output.status.success(),
        "password entry cancelled or no display available; headless users can use --password-stdin"
    );
    let bytes = Zeroizing::new(output.stdout);
    let value = std::str::from_utf8(&bytes)?;
    PackPassword::new(value.strip_suffix('\n').unwrap_or(value).to_owned())
}
