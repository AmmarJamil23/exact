use super::*;
use exact_windows_form::Form;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_core::HSTRING;

pub(super) struct Saves {
    name: Option<String>,
    deadline: Option<Instant>,
    failed: bool,
    pub notice: Option<Notice>,
}

pub(super) struct Notice {
    title: String,
    error: Option<String>,
    closing: bool,
}

impl Saves {
    pub fn open(form: &mut Form, file: Option<PathBuf>) -> std::result::Result<Self, String> {
        let mut saves = Self {
            name: None,
            deadline: None,
            failed: false,
            notice: None,
        };
        if let Some(path) = file {
            form.bind_document(&path)?;
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            saves.notice = Some(Notice {
                title: name.clone(),
                error: None,
                closing: false,
            });
            saves.name = Some(name);
        }
        Ok(saves)
    }

    pub fn changed(&mut self) {
        if let Some(name) = &self.name {
            if self.deadline.is_none() && !self.failed {
                // Bound the first unsaved edit even if typing never pauses.
                self.deadline = Some(Instant::now() + Duration::from_millis(400));
                self.notice = Some(Notice {
                    title: format!("• {name}"),
                    error: None,
                    closing: false,
                });
            }
        }
    }

    pub fn wait(&self) -> Option<Duration> {
        self.deadline
            .map(|when| when.saturating_duration_since(Instant::now()))
    }

    pub fn checkpoint(&mut self, form: &mut Form) {
        if self.wait() == Some(Duration::ZERO) {
            self.write(form, false);
        }
    }

    pub fn close(&mut self, form: &mut Form) -> bool {
        self.write(form, true);
        !self.failed
    }

    pub(super) fn write(&mut self, form: &mut Form, closing: bool) {
        if self.name.is_some() {
            self.report(form.save_document().err(), closing);
        }
    }

    pub(super) fn recover(&mut self, form: &mut Form, path: &Path) {
        if !self.failed {
            return;
        }
        match form.save_document_as(path) {
            Ok(()) => {
                self.name = Some(path.file_name().unwrap().to_string_lossy().into_owned());
                self.report(None, false);
            }
            Err(error) => self.report(Some(format!("{}: {error}", path.display())), false),
        }
    }

    fn report(&mut self, error: Option<String>, closing: bool) {
        let Some(name) = &self.name else { return };
        self.deadline = None;
        self.failed = error.is_some();
        let title = if self.failed {
            format!("Unsaved · {name}")
        } else {
            name.clone()
        };
        self.notice = Some(Notice {
            title,
            error,
            closing,
        });
    }
}

impl Notice {
    pub unsafe fn show(&self, window: &Window) -> Result<()> {
        SetWindowTextW(window.hwnd, &HSTRING::from(self.title.as_str()))?;
        let Some(error) = &self.error else {
            return Ok(());
        };
        if self.closing {
            window.shutdown.set(Shutdown::Open);
            let message = format!("{error}\n\nChoose No to keep editing. Press Ctrl+S to retry or choose a new name if saving fails again.\n\nDiscard unsaved edits and close?");
            if MessageBoxW(
                Some(window.hwnd),
                &HSTRING::from(message),
                w!("Could not save"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
            {
                PostQuitMessage(0);
            }
        } else if !window.closing() {
            let message = format!("{error}\n\nAutomatic saving has stopped. Choose No to keep editing and Ctrl+S to retry.\n\nSave under a new name and continue editing the new file?");
            if MessageBoxW(
                Some(window.hwnd),
                &HSTRING::from(message),
                w!("Could not save"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
            {
                match crate::files::save_as(window.hwnd) {
                    Ok(Some(path)) => window.post(Event::SaveAs(path))?,
                    Ok(None) => (),
                    Err(error) => {
                        MessageBoxW(
                            Some(window.hwnd),
                            &HSTRING::from(error.as_str()),
                            w!("Could not choose a file"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                }
            }
        }
        Ok(())
    }
}
