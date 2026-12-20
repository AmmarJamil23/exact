//! Where a session keeps its world's save across launches (LLP 1187.000 A14):
//! files in a directory the app gives, never a place of the process's own.
#![forbid(unsafe_code)]

use exact_game_host::Refusal;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// One world's save and any refused envelopes set aside beside it. One session
/// holds a world's files at a time: the lock is taken non-blockingly before the
/// save is read, on the frame thread, and let go when the store drops there.
pub struct SaveStore {
    dir: PathBuf,
    stem: String,
    save: PathBuf,
    inhibit_save: AtomicBool,
    _lock: File,
}

/// A surface name as a file stem: letters, digits, `-` and `_` as they are,
/// and every other byte as `%` and two hex digits, so no name leaves the
/// directory and two names never share a file.
fn stem(surface: &str) -> String {
    let mut out = String::with_capacity(surface.len());
    for byte in surface.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl SaveStore {
    /// Makes `dir` if it is missing and takes the world's lock without
    /// blocking, refusing when another session of this world already holds it.
    pub fn open(dir: &Path, surface: &str) -> Result<Self, Refusal> {
        let refuse = |what: &str, why: io::Error| failure(dir, what, why);
        // Resolve links once so the lock and every write use the same directory.
        let dir = fs::create_dir_all(dir)
            .and_then(|_| dir.canonicalize())
            .map_err(|why| refuse("be prepared", why))?;
        let stem = stem(surface);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("{stem}.lock")))
            .map_err(|why| refuse("open its lock", why))?;
        lock.try_lock().map_err(|why| match why {
            TryLockError::WouldBlock => Refusal(format!(
                "the world's save directory {} is already locked by another session for {surface}; fix: close the existing session before mounting {surface} again",
                dir.display()
            )),
            TryLockError::Error(why) => refuse("take its lock", why),
        })?;
        Ok(Self {
            save: dir.join(format!("{stem}.save")),
            stem,
            inhibit_save: AtomicBool::new(false),
            _lock: lock,
            dir,
        })
    }

    /// The save last written whole, or none if no save was ever written.
    pub fn load(&self) -> Result<Option<Vec<u8>>, Refusal> {
        match fs::read(&self.save) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
            Err(why) => Err(failure(&self.dir, "read its save", why)),
        }
    }

    /// Replaces the save whole, unless a refused envelope could not be set
    /// aside durably in this session.
    pub fn keep(&self, bytes: &[u8]) -> Result<(), Refusal> {
        if self.inhibit_save.load(Ordering::SeqCst) {
            return Err(Refusal(format!(
                "refused to replace {} because a previous refused save could not be set aside; fix: make {} writable and preserve the existing save",
                self.save.display(),
                self.dir.display()
            )));
        }
        self.write_whole(&self.save, bytes)
    }

    fn aside_path(&self, slot: u32) -> PathBuf {
        if slot == 1 {
            self.dir.join(format!("{}.aside", self.stem))
        } else {
            self.dir.join(format!("{}.aside.{slot}", self.stem))
        }
    }

    /// Keeps each distinct refused envelope beside the save without
    /// overwriting any earlier set-aside file. If preserving fails, further
    /// replacements of `world.save` are inhibited so the refused save is not
    /// lost.
    pub fn set_aside(&self, bytes: &[u8]) -> Result<(), Refusal> {
        let mut slot = 1u32;
        loop {
            let path = self.aside_path(slot);
            match path.try_exists() {
                Ok(true) => match fs::read(&path) {
                    Ok(existing) if existing == bytes => return Ok(()),
                    Ok(_) => {
                        slot = slot.checked_add(1).ok_or_else(|| {
                            self.inhibit_save.store(true, Ordering::SeqCst);
                            Refusal(format!(
                                "too many set-aside saves in {}; fix: clear old set-aside files",
                                self.dir.display()
                            ))
                        })?;
                    }
                    Err(why) => {
                        self.inhibit_save.store(true, Ordering::SeqCst);
                        return Err(failure(&self.dir, "read its set-aside save", why));
                    }
                },
                Ok(false) => {
                    let result = self.write_whole(&path, bytes);
                    if result.is_err() {
                        self.inhibit_save.store(true, Ordering::SeqCst);
                    }
                    return result;
                }
                Err(why) => {
                    self.inhibit_save.store(true, Ordering::SeqCst);
                    return Err(failure(&self.dir, "look for its set-aside save", why));
                }
            }
        }
    }

    /// The bytes reach the disk under a name of their own, are synced, and
    /// then replace `to` by a rename, which is synced too: a crash leaves the
    /// old file or the new one, never part of one.
    fn write_whole(&self, to: &Path, bytes: &[u8]) -> Result<(), Refusal> {
        let mut partial = to.as_os_str().to_owned();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let written = (|| {
            let mut file = File::create(&partial)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&partial, to)?;
            File::open(&self.dir)?.sync_all()
        })();
        written.map_err(|why| failure(&self.dir, "write a save whole", why))
    }
}

fn failure(dir: &Path, what: &str, why: io::Error) -> Refusal {
    Refusal(format!(
        "the world's save directory {} could not {what} ({why}); fix: give the world a writable directory of the app's",
        dir.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("exact-world-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_save_is_replaced_whole_and_each_distinct_set_aside_is_kept() {
        let dir = scratch("whole");
        let store = SaveStore::open(&dir, "world").unwrap();
        assert_eq!(store.load().unwrap(), None);
        store.keep(b"one").unwrap();
        store.keep(b"two").unwrap();
        assert_eq!(store.load().unwrap().as_deref(), Some(&b"two"[..]));
        store.set_aside(b"refused-a").unwrap();
        store.set_aside(b"refused-a").unwrap();
        store.set_aside(b"refused-b").unwrap();
        assert_eq!(fs::read(dir.join("world.aside")).unwrap(), b"refused-a");
        assert_eq!(fs::read(dir.join("world.aside.2")).unwrap(), b"refused-b");
        let mut names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["world.aside", "world.aside.2", "world.lock", "world.save"]
        );
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_set_aside_inhibits_overwriting_the_existing_save() {
        let dir = scratch("inhibit");
        let store = SaveStore::open(&dir, "world").unwrap();
        store.keep(b"incompatible-save").unwrap();
        fs::create_dir(dir.join("world.aside")).unwrap();
        let why = store.set_aside(b"incompatible-save").unwrap_err();
        assert!(why.0.contains("set-aside"), "{why:?}");
        let blocked = store.keep(b"fresh-world").unwrap_err();
        assert!(blocked.0.contains("refused to replace"), "{blocked:?}");
        assert_eq!(
            fs::read(dir.join("world.save")).unwrap(),
            b"incompatible-save"
        );
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn saves_stay_with_the_directory_locked_at_mount() {
        use std::os::unix::fs::symlink;

        let root = scratch("alias");
        let link = root.join("current");
        let other = SaveStore::open(&root.join("other"), "world").unwrap();
        symlink(".", &link).unwrap();
        let first = SaveStore::open(&link, "world").unwrap();
        fs::remove_file(&link).unwrap();
        symlink("other", &link).unwrap();
        other.keep(b"two").unwrap();
        first.keep(b"one").unwrap();
        assert_eq!(other.load().unwrap().unwrap(), b"two");
        assert_eq!(fs::read(root.join("world.save")).unwrap(), b"one");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn opening_an_already_locked_surface_refuses_without_blocking() {
        let dir = scratch("busy");
        let first = SaveStore::open(&dir, "world").unwrap();
        let why = SaveStore::open(&dir, "world").err().expect("busy refusal");
        assert!(
            why.0.contains("already locked") && why.0.contains("fix:"),
            "{why:?}"
        );
        drop(first);
        let second = SaveStore::open(&dir, "world").unwrap();
        drop(second);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_surface_name_stays_in_its_directory() {
        assert_eq!(stem("world"), "world");
        assert_eq!(stem("../x.y"), "%2E%2E%2Fx%2Ey");
        assert_ne!(stem("a%2E"), stem("a."));
    }
}
