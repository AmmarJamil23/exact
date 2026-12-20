//! Where a session keeps its world's save across launches (LLP 1187.000 A14):
//! files in a directory the app gives, never a place of the process's own.
#![forbid(unsafe_code)]

use exact_game_host::Refusal;
#[cfg(unix)]
use rustix::fs::{openat, renameat, unlinkat, AtFlags, Mode, OFlags};
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The frame thread locks the world's files before reading and releases them on drop.
pub struct SaveStore {
    dir: PathBuf,
    #[cfg(unix)]
    handle: File,
    save: PathBuf,
    inhibit_save: Mutex<bool>,
    lock: File,
    owner: u32,
}

impl Drop for SaveStore {
    fn drop(&mut self) {
        // A child between fork and exec may still hold a copy of the descriptor.
        if self.owner == std::process::id() {
            let _ = self.lock.unlock();
        }
    }
}

/// Escape each unsafe byte so names stay distinct and inside the directory.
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

// Keep all file operations relative to the directory the mount actually locked.
// Even the last pathname check can race a directory move before rename.
#[cfg(unix)]
fn file_at(directory: &File, name: &Path, flags: OFlags) -> io::Result<File> {
    let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(openat(directory, name, flags, Mode::from_raw_mode(0o666))?.into())
}

impl SaveStore {
    /// Prepare the directory and take the world's lock without blocking.
    pub fn open(dir: &Path, surface: &str) -> Result<Self, Refusal> {
        let refuse = |what: &str, why: io::Error| failure(dir, what, why);
        // Resolve links once so the lock and every write use the same directory.
        let dir = fs::create_dir_all(dir)
            .and_then(|_| dir.canonicalize())
            .map_err(|why| refuse("be prepared", why))?;
        let stem = stem(surface);
        let name = PathBuf::from(format!("{stem}.lock"));
        #[cfg(unix)]
        let directory = File::open(&dir).map_err(|why| refuse("open", why))?;
        #[cfg(unix)]
        let lock = file_at(&directory, &name, OFlags::CREATE | OFlags::WRONLY);
        #[cfg(not(unix))]
        let lock = File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(dir.join(name));
        let lock = lock.map_err(|why| refuse("open its lock", why))?;
        lock.try_lock().map_err(|why| match why {
            TryLockError::WouldBlock => Refusal(format!(
                "the world's save directory {} is already locked by another session for {surface}; fix: close the existing session before mounting {surface} again",
                dir.display()
            )),
            TryLockError::Error(why) => refuse("take its lock", why),
        })?;
        Ok(Self {
            save: format!("{stem}.save").into(),
            #[cfg(unix)]
            handle: directory,
            inhibit_save: Mutex::new(false),
            lock,
            owner: std::process::id(),
            dir,
        })
    }

    /// The save last written whole, or none if no save was ever written.
    pub fn load(&self) -> Result<Option<Vec<u8>>, Refusal> {
        self.read(&self.save, "read its save")
    }

    fn read(&self, path: &Path, what: &str) -> Result<Option<Vec<u8>>, Refusal> {
        #[cfg(unix)]
        let result = file_at(&self.handle, path, OFlags::RDONLY).and_then(|mut file| {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes)?;
            Ok(bytes)
        });
        #[cfg(not(unix))]
        let result = fs::read(self.dir.join(path));
        #[cfg(unix)]
        self.check_lock().map_err(|e| failure(&self.dir, what, e))?;
        match result {
            Ok(bytes) => Ok(Some(bytes)),
            Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
            Err(why) => Err(failure(&self.dir, what, why)),
        }
    }

    /// Replace the whole save only if all refused envelopes are safe.
    pub fn keep(&self, bytes: &[u8]) -> Result<(), Refusal> {
        let inhibited = self.inhibit_save.lock().unwrap();
        if *inhibited {
            return Err(Refusal(format!(
                "refused to replace {} after a failed set-aside; fix: preserve the save and make its directory writable",
                self.dir.join(&self.save).display()
            )));
        }
        self.write_whole(&self.save, bytes)
    }

    /// Preserve each distinct refusal. If that fails, leave the original save untouched.
    pub fn set_aside(&self, bytes: &[u8]) -> Result<(), Refusal> {
        let mut inhibited = self.inhibit_save.lock().unwrap();
        self.preserve(bytes).inspect_err(|_| *inhibited = true)
    }

    fn preserve(&self, bytes: &[u8]) -> Result<(), Refusal> {
        let first = self.save.with_extension("aside");
        let later = (2..=u32::MAX).map(|n| self.save.with_extension(format!("aside.{n}")));
        // A link to the live save would follow its next replacement.
        let paths = std::iter::once(first).chain(later);
        for path in paths.filter(|p| !self.dir.join(p).is_symlink()) {
            match self.read(&path, "read its set-aside save")? {
                Some(existing) if existing == bytes => return Ok(()),
                Some(_) => continue,
                None => return self.write_whole(&path, bytes),
            }
        }
        Err(Refusal(format!(
            "too many set-aside saves in {}; fix: clear old set-aside files",
            self.dir.display()
        )))
    }

    // A session can outlive the directory it locked, even across a single read or sync.
    #[cfg(unix)]
    fn check_lock(&self) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let lock = self.dir.join(self.save.with_extension("lock"));
        for (file, path) in [(&self.handle, &self.dir), (&self.lock, &lock)] {
            let held = file.metadata()?;
            let current = path.symlink_metadata()?;
            if (held.dev(), held.ino()) != (current.dev(), current.ino()) {
                return Err(io::Error::other("save lock replaced; remount the world"));
            }
        }
        Ok(())
    }

    /// A crash leaves the old file or the new one, never a partial save.
    fn write_whole(&self, to: &Path, bytes: &[u8]) -> Result<(), Refusal> {
        self.replace(to, bytes)
            .map_err(|why| failure(&self.dir, "write a save whole", why))
    }

    fn replace(&self, to: &Path, bytes: &[u8]) -> io::Result<()> {
        #[cfg(unix)]
        self.check_lock()?;
        let partial = to.with_added_extension("partial");
        #[cfg(unix)]
        let create = || {
            let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY;
            file_at(&self.handle, &partial, flags)
        };
        #[cfg(not(unix))]
        let create = || File::create_new(self.dir.join(&partial));
        let mut file = match create() {
            Err(why) if why.kind() == ErrorKind::AlreadyExists => {
                // Writes are serialized. Unlink a leftover without following links.
                #[cfg(unix)]
                unlinkat(&self.handle, &partial, AtFlags::empty())?;
                #[cfg(not(unix))]
                fs::remove_file(self.dir.join(&partial))?;
                create()?
            }
            result => result?,
        };
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        self.check_lock()?;
        self.publish(&partial, to)
    }

    #[cfg(unix)]
    fn publish(&self, partial: &Path, to: &Path) -> io::Result<()> {
        renameat(&self.handle, partial, &self.handle, to)?;
        self.handle.sync_all()?;
        self.check_lock()
    }

    #[cfg(not(unix))]
    fn publish(&self, partial: &Path, to: &Path) -> io::Result<()> {
        fs::rename(self.dir.join(partial), self.dir.join(to))?;
        File::open(&self.dir)?.sync_all()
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

    #[cfg(unix)]
    #[test]
    fn a_move_between_lock_check_and_rename_cannot_publish_another_partial() {
        let root = scratch("move");
        let dir = root.join("live");
        let old = SaveStore::open(&dir, "world").unwrap();
        let partial = old.save.with_added_extension("partial");
        fs::write(dir.join(&partial), b"one").unwrap();
        old.check_lock().unwrap();
        fs::rename(&dir, root.join("archive")).unwrap();
        let current = SaveStore::open(&dir, "world").unwrap();
        current.keep(b"two").unwrap();
        fs::write(dir.join(&partial), b"incomplete").unwrap();
        assert!(old.publish(&partial, &old.save).is_err());
        assert_eq!(current.load().unwrap().unwrap(), b"two");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_save_is_replaced_whole_and_each_distinct_set_aside_is_kept() {
        let dir = scratch("whole");
        let store = SaveStore::open(&dir, "world").unwrap();
        assert_eq!(store.load().unwrap(), None);
        store.keep(b"one").unwrap();
        // A stale staging name must not let a write truncate a durable file.
        fs::hard_link(dir.join("world.save"), dir.join("world.aside.partial")).unwrap();
        store.set_aside(b"refused-a").unwrap();
        assert_eq!(store.load().unwrap().unwrap(), b"one");
        fs::hard_link(dir.join("world.aside"), dir.join("world.save.partial")).unwrap();
        store.keep(b"two").unwrap();
        assert_eq!(store.load().unwrap().as_deref(), Some(&b"two"[..]));
        store.set_aside(b"refused-a").unwrap();
        store.set_aside(b"refused-b").unwrap();
        assert_eq!(fs::read(dir.join("world.aside")).unwrap(), b"refused-a");
        assert_eq!(fs::read(dir.join("world.aside.2")).unwrap(), b"refused-b");
        assert!(dir.join("world.save").is_file());
        assert!(dir.join("world.lock").is_file());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("world.save", dir.join("world.aside.3")).unwrap();
            store.set_aside(b"two").unwrap();
            store.keep(b"three").unwrap();
            assert_eq!(fs::read(dir.join("world.aside.4")).unwrap(), b"two");
        }
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_set_aside_inhibits_overwriting_the_existing_save() {
        let dir = scratch("inhibit");
        let store = SaveStore::open(&dir, "world").unwrap();
        let old = b"incompatible-save";
        store.keep(old).unwrap();
        fs::create_dir(dir.join("world.aside")).unwrap();
        let why = store.set_aside(old).unwrap_err();
        assert!(why.0.contains("set-aside"), "{why:?}");
        let blocked = store.keep(b"fresh-world").unwrap_err();
        assert!(blocked.0.contains("refused to replace"), "{blocked:?}");
        assert_eq!(fs::read(dir.join("world.save")).unwrap(), old);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn opening_an_already_locked_surface_refuses_without_blocking() {
        let dir = scratch("busy");
        let first = SaveStore::open(&dir, "world").unwrap();
        let Refusal(msg) = SaveStore::open(&dir, "world").err().unwrap();
        assert!(
            msg.contains("already locked") && msg.contains("fix:"),
            "{msg}"
        );
        #[cfg(unix)]
        let _inherited = first.lock.try_clone().unwrap();
        drop(first);
        drop(SaveStore::open(&dir, "world").unwrap());
        #[cfg(unix)]
        {
            fs::remove_file(dir.join("world.lock")).unwrap();
            std::os::unix::fs::symlink("world.save", dir.join("world.lock")).unwrap();
            assert!(SaveStore::open(&dir, "world").is_err());
            assert!(!dir.join("world.save").exists());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_surface_name_stays_in_its_directory() {
        assert_eq!(stem("world"), "world");
        assert_eq!(stem("../x.y"), "%2E%2E%2Fx%2Ey");
        assert_ne!(stem("a%2E"), stem("a."));
    }
}
