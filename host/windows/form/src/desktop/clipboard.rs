pub(super) use exact_windows::clipboard::{has_text, paste};
use windows::Win32::Foundation::HWND;
use windows_core::Result;

pub(super) fn replacement(
    hwnd: HWND,
    store: &exact_windows_editor::tsf::Store,
    command: u32,
    multiline: bool,
) -> Result<Option<String>> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    store.stop_group();
    if command == WM_PASTE {
        return paste(hwnd, multiline);
    }
    if store.selection().is_empty() {
        return Ok(None);
    }
    if command == WM_CLEAR {
        return Ok(Some(String::new()));
    }
    exact_windows::clipboard::write(hwnd, store.selected_rope()?.chunks())?;
    Ok((command == WM_CUT).then(String::new))
}
