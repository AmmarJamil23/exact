#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

use exact_fs::{run_document, DocumentLease, FsOp, FsResult};
use exact_grants::GrantSet;
use exact_plan::{Plan, Value};
use exact_windows::{Answer, Calls, Sources};
use std::{
    collections::HashMap,
    fs::File,
    path::Path,
    sync::{mpsc, Arc},
};

#[cfg(test)]
#[path = "../tests/files/folder.rs"]
mod tests;

const PAGE: usize = 128;

fn plan() -> Result<Plan, String> {
    Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/files.plan")))
        .map_err(|e| format!("Cannot load Files: {e:?}"))
}

struct Folder {
    root: Arc<File>,
    name: String,
    grants: GrantSet,
    ids: HashMap<String, String>,
}

struct Entry {
    id: String,
    name: String,
    folder: bool,
    file: bool,
    size: u64,
}

struct Page {
    location: String,
    up: String,
    total: usize,
    more: bool,
    entries: Vec<Entry>,
}

impl Page {
    fn value(self) -> Value {
        let rows = self
            .entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                Value::record(vec![
                    entry.id.into(),
                    entry.name.into(),
                    Value::Bool(entry.folder),
                    Value::Bool(entry.file),
                    Value::Number(entry.size as f64),
                    Value::Number(index as f64),
                ])
            })
            .collect();
        Value::record(vec![
            self.location.into(),
            self.up.into(),
            Value::Number(self.total as f64),
            Value::Bool(self.more),
            Value::list(rows),
        ])
    }
}

impl Folder {
    fn open(path: &Path) -> Result<Self, String> {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            };
            options.custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0);
        }
        let root = options.open(path).map_err(|e| e.to_string())?;
        if !root.metadata().map_err(|e| e.to_string())?.is_dir() {
            return Err("Choose a folder.".into());
        }
        Ok(Self {
            root: Arc::new(root),
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            grants: GrantSet::parse("fs.read doc:/1").map_err(|e| e.to_string())?,
            ids: HashMap::new(),
        })
    }

    fn query(&self, op: FsOp, relative: &str) -> Result<FsResult, String> {
        let lease = DocumentLease::directory(self.root.clone(), relative.to_owned(), Arc::new(()))
            .map_err(|e| e.to_string())?;
        let provider = move |_: &str, _| Ok(lease.clone());
        run_document(&self.grants, Some(&provider), op, "doc:/1", None).map_err(|e| e.to_string())
    }

    fn read(&mut self, id: &str, page: usize) -> Result<Page, String> {
        let relative = if id.is_empty() {
            ""
        } else {
            self.ids
                .get(id)
                .ok_or("Choose a folder from the current page.")?
                .as_str()
        };
        let FsResult::Names(mut names) = self.query(FsOp::ReadDir, relative)? else {
            return Err("Expected directory names.".into());
        };
        names.sort_by_cached_key(|s| s.to_lowercase());
        let total = names.len();
        let start = page
            .checked_mul(PAGE)
            .filter(|&n| n < total || n == 0)
            .ok_or("This page is no longer available.")?;
        let mut ids = HashMap::new();
        let prefix = getrandom::u64().map_err(|e| e.to_string())?;
        let up = if let Some((parent, _)) = relative.rsplit_once('/') {
            let up = format!("{prefix}-up");
            ids.insert(up.clone(), parent.to_string());
            up
        } else {
            String::new()
        };
        let mut location = self.name.clone();
        if !relative.is_empty() {
            ids.insert(id.to_owned(), relative.to_string());
            location.push_str("  /  ");
            location.push_str(&relative.replace('/', "  /  "));
        }
        let mut entries = Vec::new();
        for name in names.into_iter().skip(start).take(PAGE) {
            let child = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let (folder, file, size) = match self.query(FsOp::Stat, &child) {
                Ok(FsResult::Stat(s)) => (s.is_directory, s.is_file, s.size),
                _ => (false, false, 0),
            };
            let key = format!("{prefix}-{}", entries.len());
            if folder {
                ids.insert(key.clone(), child);
            }
            entries.push(Entry {
                id: key,
                name,
                folder,
                file,
                size,
            });
        }
        self.ids = ids;
        Ok(Page {
            location,
            up,
            total,
            more: start + PAGE < total,
            entries,
        })
    }

    fn worker(mut self) -> Result<DirectoryCalls, String> {
        let (send, recv) = mpsc::sync_channel::<(String, usize, Answer)>(1);
        std::thread::Builder::new()
            .name("Directory".into())
            .spawn(move || {
                for (key, page, answer) in recv {
                    answer.give(self.read(&key, page).map(Page::value));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(DirectoryCalls(send))
    }
}

struct DirectoryCalls(mpsc::SyncSender<(String, usize, Answer)>);

impl Sources for DirectoryCalls {
    const NAMES: &'static [&'static str] = &["folder"];
}

impl Calls for DirectoryCalls {
    fn call(&mut self, _: &str, args: &[Value], answer: Answer) {
        let [key, Value::Number(page), Value::Number(_)] = args else {
            return answer.give(Err("Expected a folder, page and revision.".into()));
        };
        let Some(key) = key.as_str().filter(|_| *page >= 0. && page.fract() == 0.) else {
            return answer.give(Err("Invalid folder or page.".into()));
        };
        use mpsc::TrySendError::{Disconnected, Full};
        match self.0.try_send((key.to_owned(), *page as usize, answer)) {
            Ok(()) => (),
            Err(Full((_, _, answer)) | Disconnected((_, _, answer))) => {
                answer.give(Err("The folder is busy. Try again.".into()));
            }
        }
    }
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("Run Files on Windows.".into())
}

#[cfg(windows)]
fn choose() -> windows::core::Result<Option<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows::core::w;
    use windows::Win32::{Foundation::ERROR_CANCELLED, System::Com::*, UI::Shell::*};
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(w!("Choose a folder to browse"))?;
            dialog.SetOptions(
                dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            if let Err(e) = dialog.Show(None) {
                if e.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(None);
                }
                return Err(e);
            }
            let text = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = std::ffi::OsString::from_wide(text.as_wide());
            CoTaskMemFree(Some(text.0.cast()));
            Ok(Some(path.into()))
        })();
        CoUninitialize();
        result
    }
}

#[cfg(windows)]
fn launch() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let root = match args.next() {
        Some(path) if args.len() == 0 => path.into(),
        Some(_) => return Err("Choose one folder at a time.".into()),
        None => match choose().map_err(|e| e.to_string())? {
            Some(path) => path,
            None => return Ok(()),
        },
    };
    exact_windows::run_with_calls(plan()?, Folder::open(&root)?.worker()?)
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    launch().inspect_err(|error| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(error.as_str()),
            w!("Files"),
            MB_ICONERROR,
        );
    })
}
