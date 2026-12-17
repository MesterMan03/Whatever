//! Native prompts only. A dismissal or unavailable UI cannot grant access.
#[cfg(all(windows, not(target_vendor = "uwp")))]
pub fn microphone_consent(message: &str) -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};
    let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
    // SAFETY: the UTF-16 buffers live until this synchronous call returns.
    let answer = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("Whatever  /  Microphone access"),
            MB_YESNOCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TASKMODAL,
        )
    };
    match answer {
        IDYES => Some(true),
        IDNO => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
pub fn microphone_consent(message: &str) -> Option<bool> {
    let result = std::process::Command::new("zenity")
        .args([
            "--question",
            "--no-markup",
            "--default-cancel",
            "--title=Whatever microphone access",
            "--ok-label=Allow",
            "--cancel-label=Deny",
            "--text",
            message,
        ])
        .status()
        .ok()?;
    match result.code()? {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub fn microphone_consent(message: &str) -> Option<bool> {
    let result = std::process::Command::new("/usr/bin/osascript")
        .args(["-e","on run argv","-e",
        "button returned of (display dialog (item 1 of argv) with title \"Whatever microphone access\" buttons {\"Deny\", \"Allow\"} default button \"Deny\")",
        "-e","end run","--",message]).output().ok()?;
    if !result.status.success() {
        return None;
    }
    match std::str::from_utf8(&result.stdout).ok()?.trim() {
        "Allow" => Some(true),
        "Deny" => Some(false),
        _ => None,
    }
}

#[cfg(any(target_vendor = "uwp", target_os = "ios", target_os = "android"))]
pub fn microphone_consent(_: &str) -> Option<bool> {
    None
}
