use exact_windows_form::FormPlan;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::Win32::{Foundation::HWND, UI::Controls::Dialogs::*};
use windows_core::{w, PWSTR};

pub fn companion() -> Result<Option<FormPlan>, String> {
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_extension("plan");
    match std::fs::read(&path) {
        Ok(bytes) => FormPlan::decode(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn launch(plan: FormPlan) -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let file = args.next();
    if args.next().is_some() {
        return Err("Open one Markdown file at a time.".into());
    }
    unsafe {
        exact_windows::with_window(Some(crate::desktop::root), |raw| {
            let hwnd = HWND(raw);
            let path = match file {
                Some(path) => PathBuf::from(path),
                None => match choose(hwnd)? {
                    Some(path) => path,
                    None => return Ok(()),
                },
            };
            crate::desktop::run(hwnd, plan, Some(path))
        })
    }
}

unsafe fn choose(hwnd: HWND) -> Result<Option<PathBuf>, String> {
    let mut name = vec![0u16; 32768];
    let mut request = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrTitle: w!("Open a note or type a new name"),
        lpstrFilter: w!("Markdown (*.md)\0*.md\0"),
        lpstrDefExt: w!("md"),
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_CREATEPROMPT
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut request).as_bool() {
        let end = name
            .iter()
            .position(|&n| n == 0)
            .ok_or("The file name is too long.")?;
        return Ok(Some(OsString::from_wide(&name[..end]).into()));
    }
    let code = CommDlgExtendedError().0;
    if code == 0 {
        Ok(None)
    } else {
        Err(format!("Could not choose a note ({code})."))
    }
}
