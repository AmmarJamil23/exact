//! The taskbar jump list shows the manifest's `shortcuts` first, then the
//! list the app last set with `setAppShortcuts` (LLP 1133.023 D3, D17).
//! The build's compatibility record supplies the manifest tasks
//! (`bake/src/compat.rs`). The Windows package in `packages/quick-actions/windows`
//! sends replacements for the app's list through the host's desktop services.
//! Each task runs this executable with one argument, the location that
//! `exact_painted::app::launch_location` reads on the next launch.
//!
//! The calls are those of Microsoft's taskbar extensions
//! (<https://learn.microsoft.com/windows/win32/shell/taskbar-extensions>):
//! `ICustomDestinationList::BeginList`, `AddUserTasks` with an
//! `IObjectCollection` of `IShellLinkW`, each titled by its property store's
//! `PKEY_Title`, then `CommitList`. An unpackaged app may set one.
//!
//! A commit replaces every task. To restore the app's list at the next
//! launch, the worker saves it in `%LOCALAPPDATA%\exact\<app id>\jump-list.json`.
//! A scripted drive leaves both the file and the shell's list alone.
#![allow(unsafe_code)]

use std::cell::{Cell, OnceCell};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

#[cfg(windows)]
use windows::core::{Interface, HSTRING, PCWSTR};
#[cfg(windows)]
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
#[cfg(windows)]
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
#[cfg(windows)]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
#[cfg(windows)]
use windows::Win32::System::Variant::VT_LPWSTR;
#[cfg(windows)]
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
#[cfg(windows)]
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
#[cfg(windows)]
use windows::Win32::UI::Shell::{
    DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, SHStrDupW,
    ShellLink,
};

/// Desktop services can receive a replacement before the first frame.
/// An empty replacement clears even a list kept by the previous launch.
#[derive(Default)]
pub(crate) struct JumpList {
    started: Cell<bool>,
    pending: Cell<Option<Vec<Task>>>,
    worker: OnceCell<Sender<Vec<Task>>>,
}

impl JumpList {
    pub(crate) fn set_app(&self, items: &[serde_json::Value]) -> Result<(), String> {
        let tasks = items
            .iter()
            .map(task)
            .collect::<Option<Vec<_>>>()
            .ok_or("invalid shortcut")?;
        if let Some(worker) = self.worker.get() {
            worker.send(tasks).map_err(|_| "jump list worker stopped")?;
        } else {
            self.pending.set(Some(tasks));
        }
        Ok(())
    }

    fn updates(&self, dynamic: bool, scripted: bool) -> Option<Receiver<Vec<Task>>> {
        if scripted || !dynamic {
            return None;
        }
        let (send, receive) = channel();
        if let Some(tasks) = self.pending.take() {
            send.send(tasks).unwrap();
        }
        self.worker.set(send).expect("one worker per desktop");
        Some(receive)
    }

    /// The shell and the file store must not delay the first frame or exit.
    #[cfg(windows)]
    pub(crate) fn after_frame<D: exact_runner::DataSource>(
        &self,
        config: &exact_painted::app::Config,
        presenter: &exact_painted::Presenter<D>,
    ) {
        if self.started.get() || !presenter.last_frame_succeeded() {
            return;
        }
        self.started.set(true);
        let scripted = exact_painted::picker::scripted();
        if scripted && std::env::var_os("EXACT_AGENT_WINDOW_READY").is_none() {
            return;
        }
        let compat = config.compat.clone();
        let dynamic = config
            .packages
            .iter()
            .any(|p| p.extension == "quick-actions");
        let updates = self.updates(dynamic, scripted).map(|receive| {
            (
                receive,
                presenter.host().runner().data_ref().app_id().to_owned(),
            )
        });
        start_detached(move || {
            super::window::boot_phase("jump-list-started");
            if std::env::var_os("EXACT_AGENT_WINDOW_READY").is_some()
                && std::env::var("EXACT_AGENT_INK_FAULT").as_deref() == Ok("slow-jump-list")
            {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            let manifest = tasks(&compat);
            let mut first = true;
            let mut commit = |tasks: &[Task]| {
                if !scripted {
                    if let Err(error) = set(tasks) {
                        eprintln!("exact-windows: the jump list's tasks: {error}");
                    }
                }
                if first {
                    super::window::boot_phase("jump-list-ready");
                    first = false;
                }
            };
            if let Some((receive, id)) = updates {
                run(manifest, &receive, store(&id).as_deref(), commit);
            } else {
                commit(&manifest);
            }
        });
    }
}

/// Only an explicit replacement changes the file. A launch that restores
/// the list must not overwrite a newer list from another instance.
fn run(
    mut manifest: Vec<Task>,
    receive: &Receiver<Vec<Task>>,
    store: Option<&Path>,
    mut commit: impl FnMut(&[Task]),
) {
    let count = manifest.len();
    for change in std::iter::once(None).chain(receive.iter().map(Some)) {
        let app = match receive.try_iter().last().or(change) {
            Some(tasks) => {
                if let Some(path) = store {
                    if let Err(error) = write(path, &tasks) {
                        eprintln!("exact-windows: keeping the app's jump list tasks: {error}");
                    }
                }
                tasks
            }
            None => store.map(read).unwrap_or_default(),
        };
        manifest.extend(app);
        commit(&manifest);
        manifest.truncate(count);
    }
}

#[cfg(any(windows, test))]
fn start_detached(work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new()
        .name("jump-list".into())
        .spawn(work)
    {
        eprintln!("exact-windows: jump list worker: {error}");
    }
}

/// A task: its title, the location it opens, and the tooltip the taskbar
/// shows for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Task {
    pub title: String,
    pub location: String,
    pub description: Option<String>,
}

/// An item with a name and an app path as a task; any other is none.
fn task(item: &serde_json::Value) -> Option<Task> {
    let title = item["name"].as_str().filter(|n| !n.is_empty())?;
    let location = item["url"]
        .as_str()
        .filter(|u| u.starts_with('/') && !u.starts_with("//"))?;
    Some(Task {
        title: title.to_owned(),
        location: location.to_owned(),
        description: (item["description"].as_str())
            .filter(|d| !d.is_empty())
            .map(str::to_owned),
    })
}

/// The manifest's items in `compat`, in order: each with a name and an app
/// path.
pub(crate) fn tasks(compat: &str) -> Vec<Task> {
    let Ok(record) = exact_painted::compat_json(compat) else {
        return Vec::new();
    };
    (record["inputs"]["shortcuts"].as_array())
        .map(|items| items.iter().filter_map(task).collect())
        .unwrap_or_default()
}

fn store(app_id: &str) -> Option<PathBuf> {
    match exact_painted::picker::store_root(app_id) {
        Ok(root) => root.map(|base| base.join("jump-list.json")),
        Err(error) => {
            eprintln!("exact-windows: jump list storage: {error:?}");
            None
        }
    }
}

/// The app's list as the last launch kept it; none when there is no file
/// or it does not read.
fn read(store: &Path) -> Vec<Task> {
    let Ok(text) = std::fs::read_to_string(store) else {
        return Vec::new();
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Array(items)) => items
            .iter()
            .map(task)
            .collect::<Option<_>>()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn write(store: &Path, tasks: &[Task]) -> std::io::Result<()> {
    if let Some(dir) = store.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let items: Vec<serde_json::Value> = (tasks.iter())
        .map(|t| serde_json::json!({ "name": t.title, "url": t.location, "description": t.description }))
        .collect();
    let temporary = store.with_extension(format!("{}.tmp", std::process::id()));
    let saved = std::fs::write(&temporary, serde_json::Value::Array(items).to_string())
        .and_then(|()| std::fs::rename(&temporary, store));
    if saved.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    saved
}

/// One command-line argument as `CommandLineToArgvW` reads it back: quoted,
/// a quote escaped and the backslashes before one doubled
/// (<https://learn.microsoft.com/cpp/c-language/parsing-c-command-line-arguments>).
pub(crate) fn argument(text: &str) -> String {
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in text.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
                continue;
            }
            _ => {}
        }
        if c != '\\' {
            out.extend(std::iter::repeat_n('\\', slashes));
            slashes = 0;
            out.push(c);
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

#[cfg(windows)]
fn set(tasks: &[Task]) -> windows::core::Result<()> {
    let exe = std::env::current_exe().map_err(|_| windows::core::Error::from_thread())?;
    let exe = crate::shell_path(&exe)?;
    with_list(|list| set_list(list, tasks, &exe))
}

#[cfg(windows)]
fn with_list(
    apply: impl FnOnce(&ICustomDestinationList) -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = (|| unsafe {
        let list: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        apply(&list)
    })();
    unsafe { CoUninitialize() };
    result
}

#[cfg(windows)]
fn set_list(
    list: &ICustomDestinationList,
    tasks: &[Task],
    exe: &HSTRING,
) -> windows::core::Result<()> {
    unsafe {
        let mut slots = 0u32;
        let _removed: IObjectArray = list.BeginList(&mut slots)?;
        // AddUserTasks requires at least one item. Committing without it clears old tasks.
        if tasks.is_empty() {
            return list.CommitList();
        }
        let collection: IObjectCollection =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for task in tasks {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(exe)?;
            link.SetArguments(&HSTRING::from(argument(&task.location)))?;
            link.SetIconLocation(exe, 0)?;
            if let Some(description) = &task.description {
                link.SetDescription(&HSTRING::from(description.as_str()))?;
            }
            let store: IPropertyStore = link.cast()?;
            store.SetValue(&PKEY_Title, &title(&task.title)?)?;
            store.Commit()?;
            collection.AddObject(&link)?;
        }
        let array: IObjectArray = collection.cast()?;
        list.AddUserTasks(&array)?;
        list.CommitList()
    }
}

#[cfg(windows)]
/// A `VT_LPWSTR` value, as the shell reads a link's title (a `BSTR` from
/// `PROPVARIANT::from(&str)` is another type); its drop frees the string.
fn title(text: &str) -> windows::core::Result<PROPVARIANT> {
    let mut value = PROPVARIANT::default();
    unsafe {
        let copy = SHStrDupW(PCWSTR(HSTRING::from(text).as_ptr()))?;
        let inner = &mut *value.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = copy;
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_shell_call_does_not_block_exit() {
        let (entered, entry) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        start_detached(move || {
            entered.send(()).unwrap();
            let _ = wait.recv_timeout(std::time::Duration::from_secs(2));
        });
        entry
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();
        drop(release);
    }

    fn task(title: &str, location: &str) -> Task {
        Task {
            title: title.into(),
            location: location.into(),
            description: None,
        }
    }

    /// The files the shell keeps an app's committed tasks in, one per app
    /// ID, holding each link's title, arguments and tooltip in UTF-16.
    #[cfg(windows)]
    fn committed_with(text: &str) -> usize {
        let dir = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap())
            .join(r"Microsoft\Windows\Recent\CustomDestinations");
        let needle: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        (std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter_map(|entry| std::fs::read(entry.path()).ok())
            .filter(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
            .count()
    }

    #[cfg(windows)]
    #[test]
    fn committed_tasks_read_back_from_the_shell() {
        let id = std::process::id();
        let marker = format!("Exact jump list test {id}.");
        let location = format!("/item/{id}?from=jump");
        let tooltip = format!("Page 3 in test {id}.");
        let manifest = format!("Add Book {id}.");
        let mut observed = Vec::new();
        with_list(|list| {
            let exe = crate::shell_path(&std::env::current_exe().unwrap())?;
            let app = HSTRING::from(format!("Exact.JumpListTest.{}", std::process::id()));
            unsafe {
                list.SetAppID(&app)?;
                let result = (|| {
                    set_list(list, &[], &exe)?;
                    let mut item = task(&marker, &location);
                    item.description = Some(tooltip.clone());
                    let add = task(&manifest, "/add");
                    set_list(list, &[add.clone(), item], &exe)?;
                    for text in [&manifest, &marker, &tooltip, &argument(&location)] {
                        observed.push(committed_with(text));
                    }
                    set_list(list, &[add], &exe)?;
                    observed.push(committed_with(&manifest));
                    observed.push(committed_with(&marker));
                    set_list(list, &[], &exe)?;
                    observed.push(committed_with(&manifest));
                    Ok(())
                })();
                let _ = list.AbortList();
                result.and(list.DeleteList(&app))
            }
        })
        .unwrap();
        // Check after DeleteList so a failure leaves no test tasks behind.
        assert_eq!(observed, [1, 1, 1, 1, 1, 0, 0]);
    }

    #[test]
    fn the_manifests_items_with_an_app_path_are_the_tasks() {
        let compat = r#"{"inputs":{"shortcuts":[{"name":"Add Book","url":"/add","description":"A new book"},{"name":"Away","url":"https://example.com"},{"name":"","url":"/x"},{"name":"Far","url":"//host/x"},{"name":"Book","url":"/book/1?from=jump"}]}}"#;
        let mut add = task("Add Book", "/add");
        add.description = Some("A new book".into());
        assert_eq!(tasks(compat), [add, task("Book", "/book/1?from=jump")]);
        assert!(tasks(r#"{"inputs":{}}"#).is_empty());
    }

    #[test]
    fn the_apps_list_follows_the_manifests_and_waits_for_the_first_frame() {
        let list = JumpList::default();
        let replace = |list: &JumpList, name: &str| {
            list.set_app(&[serde_json::json!({"name": name, "url": "/book"})])
                .unwrap()
        };
        replace(&list, "Old");
        replace(&list, "Continue A");
        let receive = list.updates(true, false).unwrap();
        let add = task("Add Book", "/add");
        let mut commits = Vec::new();
        let mut sender = Some(list);
        run(vec![add.clone()], &receive, None, |tasks| {
            commits.push(tasks.to_vec());
            match commits.len() {
                1 => {
                    let list = sender.as_ref().unwrap();
                    replace(list, "Skipped");
                    replace(list, "Continue B");
                }
                2 => sender.as_ref().unwrap().set_app(&[]).unwrap(),
                _ => drop(sender.take()),
            }
        });
        assert_eq!(
            commits,
            [
                vec![add.clone(), task("Continue A", "/book")],
                vec![add.clone(), task("Continue B", "/book")],
                vec![add],
            ]
        );
    }

    #[test]
    fn static_apps_and_scripted_drives_do_not_start_a_listener() {
        let list = JumpList::default();
        assert!(list.updates(false, false).is_none());
        assert!(list.updates(true, true).is_none());
    }

    #[test]
    fn the_apps_list_is_kept_per_app() {
        let path = |id| store(id).unwrap();
        assert!(
            path("com.exact.shelf").ends_with(Path::new("com.exact.shelf").join("jump-list.json"))
        );
        assert_ne!(path("com.exact.shelf"), path("com.exact.other"));
        assert!(store("").is_none());
        assert!(store("..").is_none());
    }

    #[test]
    fn the_kept_list_reads_back_and_a_damaged_one_reads_as_none() {
        let dir = std::env::temp_dir().join(format!("exact-jump-list-{}", std::process::id()));
        let path = dir.join("nested").join("jump-list.json");
        let mut item = task("Continue \"A\"", "/book/a");
        item.description = Some("Page 3".into());
        write(&path, &[item.clone(), task("B", "/book/b")]).unwrap();
        let expected = vec![item, task("B", "/book/b")];
        assert_eq!(read(&path), expected);
        let restored = |list: JumpList| {
            let receive = list.updates(true, false).unwrap();
            drop(list);
            let mut commits = Vec::new();
            run(Vec::new(), &receive, Some(&path), |tasks| {
                commits.push(tasks.to_vec())
            });
            commits
        };
        assert_eq!(restored(JumpList::default()), [expected]);
        let clear = JumpList::default();
        clear.set_app(&[]).unwrap();
        assert_eq!(restored(clear), [Vec::<Task>::new()]);
        assert!(read(&path).is_empty());
        std::fs::write(&path, r#"[{"name":"Valid","url":"/"},{}]"#).unwrap();
        assert!(read(&path).is_empty());
        std::fs::write(&path, "{not json").unwrap();
        assert!(read(&path).is_empty());
        assert!(read(&dir.join("missing.json")).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_argument_reads_back_as_written() {
        assert_eq!(argument("/add"), r#""/add""#);
        assert_eq!(argument(r#"/a "b"\"#), r#""/a \"b\"\\""#);
        assert_eq!(argument(r"/a\\b"), r#""/a\\b""#);
        assert_eq!(argument(r#"/a\"b"#), r#""/a\\\"b""#);
    }
}
