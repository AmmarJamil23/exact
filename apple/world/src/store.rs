//! Where a session keeps its world's save across launches (LLP 1187.000 A14):
//! files in a directory the app gives, never a place of the process's own.
#![forbid(unsafe_code)]

use exact_game_host::Refusal;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One world's save and any refused envelopes set aside beside it. One session
/// holds a world's files at a time: the lock is taken non-blockingly before the
/// save is read, on the frame thread, and let go when the store drops there.
pub struct SaveStore {
    dir: PathBuf,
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
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        // A lock that follows the save would stay on the old file after a rename.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
        let lock = options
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
            inhibit_save: Mutex::new(false),
            lock,
            owner: std::process::id(),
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

    /// Replace the whole save only if all refused envelopes are safe.
    pub fn keep(&self, bytes: &[u8]) -> Result<(), Refusal> {
        let inhibited = self.inhibit_save.lock().unwrap();
        if *inhibited {
            return Err(Refusal(format!(
                "refused to replace {} because a previous refused save could not be set aside; fix: make {} writable and preserve the existing save",
                self.save.display(),
                self.dir.display()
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
        for path in std::iter::once(first).chain(later) {
            // A link to the live save would follow its next replacement.
            if path.is_symlink() {
                continue;
            }
            match fs::read(&path) {
                Ok(existing) if existing == bytes => return Ok(()),
                Ok(_) => continue,
                Err(why) if why.kind() == ErrorKind::NotFound => {
                    return self.write_whole(&path, bytes);
                }
                Err(why) => return Err(failure(&self.dir, "read its set-aside save", why)),
            }
        }
        Err(Refusal(format!(
            "too many set-aside saves in {}; fix: clear old set-aside files",
            self.dir.display()
        )))
    }

    #[cfg(unix)]
    fn check_lock(&self) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let held = self.lock.metadata()?;
        let current = self.save.with_extension("lock").symlink_metadata()?;
        if (held.dev(), held.ino()) != (current.dev(), current.ino()) {
            return Err(io::Error::other("save lock replaced; remount the world"));
        }
        Ok(())
    }

    /// A crash leaves the old file or the new one, never a partial save.
    fn write_whole(&self, to: &Path, bytes: &[u8]) -> Result<(), Refusal> {
        let written = (|| {
            // A draining writer can outlive its directory, even across a sync.
            #[cfg(unix)]
            self.check_lock()?;
            let partial = to.with_added_extension("partial");
            let mut file = match File::create_new(&partial) {
                Err(why) if why.kind() == ErrorKind::AlreadyExists => {
                    // Writes are serialized. Unlink a leftover without following links.
                    fs::remove_file(&partial)?;
                    File::create_new(&partial)?
                }
                result => result?,
            };
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            #[cfg(unix)]
            self.check_lock()?;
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
