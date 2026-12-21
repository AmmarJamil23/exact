//! Local storage for deterministic build products. LLP 1172.008.002.
//! Consumers describe all inputs, including compiler identity and target ABI.
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

mod publish;
pub use publish::publish;
pub mod swift;
mod workspace;
pub use workspace::workspace;

fn hex(key: [u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Cache {
    root: PathBuf,
    budget: u64,
}

impl Cache {
    pub fn report(mode: &str) -> io::Result<(serde_json::Value, String)> {
        let cache = Self::local();
        let trace = cache.as_ref().and_then(Self::last_trace);
        let (products, bytes, invalid) = cache.map_or(Ok((0, 0, 0)), |c| c.inspect(mode))?;
        let missing = "No recorded lookup. Set EXACT_CACHE_TRACE=1 when building.";
        let detail = match mode {
            "verify" => format!(", {invalid} invalid"),
            "why" => format!("\n{}", trace.as_deref().unwrap_or(missing)),
            _ => String::new(),
        };
        let text = format!("{products} native build products, {bytes} bytes{detail}");
        let invalid = (mode == "verify").then_some(invalid);
        let result = serde_json::json!({
            "last_trace": trace,
            "products": products,
            "bytes": bytes,
            "invalid": invalid,
        });
        Ok((result, text))
    }

    pub fn new(root: PathBuf, budget: u64) -> Self {
        Self { root, budget }
    }

    pub fn local() -> Option<Self> {
        let path = |k| {
            env::var_os(k)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let root = path("EXACT_NATIVE_CACHE").or_else(|| {
            let base = path("XDG_CACHE_HOME")
                .or_else(|| path("LOCALAPPDATA"))
                .or_else(|| path("HOME").map(|h| h.join(".cache")))?;
            Some(base.join("exact/native"))
        })?;
        let budget = env::var("EXACT_NATIVE_CACHE_BYTES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(512 * 1024 * 1024);
        Some(Self::new(root.join("v1"), budget))
    }

    fn lock(&self, name: &str) -> io::Result<File> {
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.recursive(true).create(&self.root)?;
        let lock = File::options()
            .create(true)
            .append(true)
            .open(self.root.join(name))?;
        lock.lock()?;
        Ok(lock)
    }

    /// Readers own the returned bytes. Eviction never removes a file still needed by a linker.
    pub fn product<E>(
        &self,
        key: [u8; 32],
        build: impl FnOnce() -> Result<Vec<u8>, E>,
    ) -> Result<Vec<u8>, E> {
        if self.budget == 0 {
            return build();
        }
        let name = hex(key);
        let path = self.root.join(&name);
        // A fixed set of locks bounds metadata even for a long edit history.
        let Ok(_guard) = self.lock(&format!("build-{:02x}", key[0])) else {
            return build();
        };
        let trace = |event: &str| {
            if env::var_os("EXACT_CACHE_TRACE").is_some() {
                let line = format!("{event} {name}");
                eprintln!("native cache {line}");
                let _ = self.record(&line);
            }
        };
        if let Ok(data) = read(&path, &name, self.budget) {
            trace("hit");
            return Ok(data);
        }
        trace(if path.exists() { "invalid" } else { "miss" });
        let data = build()?;
        if data.len() as u64 + 32 <= self.budget && self.publish(&path, &name, &data).is_err() {
            trace("write failed")
        }
        Ok(data)
    }

    fn record(&self, line: &str) -> io::Result<()> {
        let mut pending = tempfile::NamedTempFile::new_in(&self.root)?;
        pending.write_all(line.as_bytes())?;
        pending.persist(self.root.join("last"))?;
        Ok(())
    }

    pub fn last_trace(&self) -> Option<String> {
        let line = fs::read_to_string(self.root.join("last")).ok()?;
        let (event, key) = line.rsplit_once(' ')?;
        (matches!(event, "hit" | "miss" | "invalid" | "write failed")
            && key.len() == 64
            && key.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(line)
    }

    fn publish(&self, path: &Path, name: &str, data: &[u8]) -> io::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        tmp.write_all(&digest(name, data))?;
        tmp.write_all(data)?;
        let _lock = self.lock("index")?;
        tmp.persist(path)?;
        self.scan("trim")?;
        Ok(())
    }

    pub fn inspect(&self, mode: &str) -> io::Result<(usize, u64, usize)> {
        let _lock = self.lock("index")?;
        self.scan(mode)
    }

    fn scan(&self, mode: &str) -> io::Result<(usize, u64, usize)> {
        let mut files = Vec::new();
        let mut bytes = 0;
        let mut invalid = 0;
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let key = name.to_string_lossy();
            if key.len() != 64
                || !key.bytes().all(|c| c.is_ascii_hexdigit())
                || !entry.file_type()?.is_file()
            {
                continue;
            }
            let meta = entry.metadata()?;
            if mode == "verify" && read(&entry.path(), &key, u64::MAX).is_err() {
                invalid += 1
            }
            bytes += meta.len();
            files.push((meta.modified()?, entry.path(), meta.len()));
        }
        let mut count = files.len();
        if mode == "trim" || mode == "prune" {
            files.sort_unstable();
            for (_, path, size) in files {
                if mode == "trim" && bytes <= self.budget {
                    break;
                }
                fs::remove_file(path)?;
                bytes -= size;
                count -= 1;
            }
        }
        Ok((count, bytes, invalid))
    }
}

fn digest(name: &str, data: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(name)
        .chain_update(data)
        .finalize()
        .into()
}

fn read(path: &Path, name: &str, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > limit || meta.len() < 32 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = fs::read(path)?;
    if data.len() < 32 || digest(name, &data[32..]) != data[..32] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if limit != u64::MAX {
        let _ = File::options()
            .write(true)
            .open(path)
            .and_then(|f| f.set_modified(SystemTime::now()));
    }
    data.drain(..32);
    Ok(data)
}
#[cfg(test)]
mod tests;
