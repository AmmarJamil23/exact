use super::*;
use exact_store_api::StoreDirectory;
use shape::{assert_files, files, Entry};

#[test]
fn a_projected_origin_keeps_its_order_across_native_start_and_relaunch() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    let source = scratch.path().join("app");
    crate::copy_app(&app(), &source).unwrap();
    let contract = source.join("app.contract");
    let text = std::fs::read_to_string(&contract).unwrap();
    let order = "  order (id)\n";
    assert_eq!(text.matches(order).count(), 1);
    std::fs::write(&contract, text.replacen(order, "  order (title desc)\n", 1)).unwrap();

    let mut session = launched_at(&source, &data, Counting).unwrap();
    for title in ["01 older", "03 newest", "02 middle"] {
        session.add(title);
        session.settle();
    }
    let expected = ["03 newest", "02 middle", "01 older"];
    assert_eq!(session.titles(), expected);
    drop(session);

    let reopened = launched_at(&source, &data, Counting).unwrap();
    assert_eq!(reopened.titles(), expected);
}

impl<D: Door> Hostless<D> {
    pub(super) fn titles(&self) -> Vec<String> {
        self.window().into_iter().map(|(_, title)| title).collect()
    }
}

/// Refusal must leave every entry in the parent untouched.
fn assert_refused(scratch: &Path, data: &Path, reason: &str) {
    let before = files(scratch);
    let refused = launched(data, Counting).map(drop).unwrap_err();
    let path = data.display();
    assert_eq!(
        refused,
        format!("the collection `notes` cannot open {path}: {reason}")
    );
    assert_files(scratch, &before);
}

fn refuse_store(directory: impl StoreDirectory, contents: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    let (handle, _) = directory.open_next(&data).unwrap();
    directory.close(handle).unwrap();
    let reason = format!(
        "the directory holds {contents}. This build keeps collections in Exact's store. \
         Move or remove the directory to start with no development rows."
    );
    assert_refused(scratch.path(), &data, &reason);
}

#[test]
fn a_sqlite_directory_is_refused_without_writes() {
    refuse_store(exact_store_sqlite::SqliteDirectory, "a SQLite store");
}

#[test]
fn a_numbered_file_directory_is_refused_without_writes() {
    refuse_store(
        exact_store_file_host::Directory::default(),
        "numbered files of format 1",
    );
}

#[test]
fn another_collection_name_is_refused_without_writes() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    let mut first = launched(&data, Counting).unwrap();
    first.add("kept");
    first.settle();
    drop(first);
    let before = files(scratch.path());

    let other = tempfile::tempdir().unwrap();
    let other = other.path();
    crate::copy_app(&app(), other).unwrap();
    let contract = other.join("app.contract");
    let source = std::fs::read_to_string(&contract).unwrap();
    std::fs::write(contract, source.replace("notes", "archive")).unwrap();
    let refused = launched_at(other, &data, Counting).map(drop).unwrap_err();
    assert_eq!(
        refused,
        format!(
            "the collection `archive` cannot open {}: its rows were written under another \
             app id or collection name than `dev.exact.notes` / `archive`. To open them, \
             restore the id and name they were written under. To start with no development \
             rows, move the directory aside.",
            data.display()
        )
    );
    assert_files(scratch.path(), &before);
}

#[test]
fn a_live_native_writer_refuses_a_second_start_without_writes() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    let mut first = launched(&data, Counting).unwrap();
    assert_refused(
        scratch.path(),
        &data,
        "another session holds the directory open. End that session before opening it here.",
    );
    first.add("still writing");
    first.settle();
    assert_eq!(first.window()[0].1, "still writing");
}

#[test]
fn a_start_creates_missing_ancestors() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("parent/data");
    assert!(files(scratch.path()).is_empty());
    let session = launched(&data, Counting).unwrap();
    assert!(session.window().is_empty());
    let after = files(scratch.path());
    assert_eq!(after.get(Path::new("parent/data")), Some(&Entry::Directory));
    assert!(matches!(
        after.get(Path::new("parent/data/selector")),
        Some(Entry::File(_))
    ));
    // The published ancestor holds its witness and nothing else beside the data.
    let witness = Path::new("parent/.exact-ancestor-published");
    assert!(matches!(after.get(witness), Some(Entry::File(_))));
    assert!(after.keys().all(|name| name == Path::new("parent")
        || name == witness
        || name.starts_with("parent/data")));
}

#[test]
fn a_data_path_that_is_a_file_is_refused_without_writes() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    std::fs::write(&data, b"keep this file").unwrap();
    assert_refused(
        scratch.path(),
        &data,
        "the data path is a file. Provide a directory.",
    );
}

#[test]
fn a_non_database_file_named_like_one_is_kept() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    let name = Path::new("data/store.sqlite");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(scratch.path().join(name), b"this is an ordinary text file").unwrap();
    let before = files(scratch.path());
    let session = launched(&data, Counting).unwrap();
    assert!(session.window().is_empty());
    let after = files(scratch.path());
    assert_eq!(after.get(name), before.get(name));
    assert!(!after.contains_key(Path::new("data.stage")));
}

#[test]
fn an_idle_writer_folds_the_native_log() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    let mut session = launched(&data, Counting).unwrap();
    let active = collection_directory(APP, "notes")().active(&data).unwrap();
    let listing = || {
        let mut files: Vec<_> = std::fs::read_dir(&active)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.unwrap();
                let bytes = entry.metadata().ok()?.len();
                Some((entry.file_name(), bytes))
            })
            .collect();
        files.sort_unstable();
        files
    };
    let before = listing();
    println!("before commits: {before:?}");
    assert!(before
        .iter()
        .all(|(name, bytes)| *bytes == 0 || !name.as_encoded_bytes().starts_with(b"r")));

    let title = "x".repeat(768 * 1024);
    for n in 0..3 {
        session.add(&format!("{n}{title}"));
        session.settle();
        assert_eq!(session.window().len(), n + 1);
    }

    let deadline = std::time::Instant::now() + BOUND;
    loop {
        let after = listing();
        if after
            .iter()
            .any(|(name, bytes)| *bytes > 2 << 20 && name.as_encoded_bytes().starts_with(b"r"))
        {
            println!("after three committed 768 KiB rows, before close: {after:?}");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no folded run: {after:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
