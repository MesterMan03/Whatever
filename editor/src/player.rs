#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
pub fn focus_editor(window: &winit::window::Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        unsafe {
            let target = HWND(handle.hwnd.get() as _);
            if windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() != target {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(target);
            }
        }
    }
}
