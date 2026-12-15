use anyhow::{Result, ensure};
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

pub use whatever_platform::{PasswordCancelled, PromptWindow};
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
            whatever_platform::branded_launch(),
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
    pub fn for_editor_open() -> Result<Self> {
        dialog("Enter the password for this game build.")
    }

    /// Send only through the child pipe, never the command line or editor log.
    pub fn send_to_player(&self, pipe: &mut std::process::ChildStdin) -> Result<()> {
        use std::io::Write;
        pipe.write_all(self.bytes())?;
        pipe.write_all(b"\n")?;
        Ok(())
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
    #[cfg(not(target_arch = "wasm32"))]
    if std::io::stdin().is_terminal() {
        return PackPassword::new(rpassword::prompt_password(format!("{message} "))?);
    }
    dialog(message)
}

fn dialog(message: &str) -> Result<PackPassword> {
    desktop_dialog(message, None)
}

fn desktop_dialog(message: &str, window: Option<&PromptWindow>) -> Result<PackPassword> {
    PackPassword::new(whatever_platform::prompt_password(message, window)?)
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
