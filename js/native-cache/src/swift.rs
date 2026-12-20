//! Swift driver workspaces and input validation (LLP 1172.008.002 D5).
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

/// The row owns the compiler cache across build products. Local builds keep it with the work.
pub fn swift_module_cache(out: &Path) -> PathBuf {
    std::env::var_os("EXACT_HOURLY_SWIFT_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // Clang records the spelling of the cache path in each module.
            // Resolve shared links before two slots can name the same module.
            let path = out.join("swift-cache");
            if path.is_symlink() {
                path.canonicalize().unwrap_or(path)
            } else {
                path
            }
        })
}

/// Hold the product directory lock until publication. A stable output path
/// keeps Swift's dependency graph valid across builds.
pub fn stage(out: &Path) -> Result<tempfile::TempDir, String> {
    let name = ".simulator-staging";
    let path = out.join(name);
    tempfile::Builder::new()
        .prefix(name)
        .rand_bytes(0)
        .tempdir_in(out)
        .map_err(|e| format!("stage {}: {e}", path.display()))
}

// Swift drops the graph when a source or link argument moves. Give the driver
// stable paths while the workspace is leased. Report errors at the real paths.
pub struct SimulatorJobs {
    pub dir: PathBuf,
    pub transport: PathBuf,
    paths: [(PathBuf, PathBuf); 2],
    _lease: fs::File,
}

impl SimulatorJobs {
    #[cfg(unix)]
    pub fn share(cache: &Path, id: &str, modules: &Path, out: &Path) -> std::io::Result<Self> {
        let (dir, _lease) =
            crate::workspace(&cache.join("simulator-jobs"), Sha256::digest(id).into(), 4)?;
        // The serialized transport module records the path and timestamp of
        // its bridging header. A new path invalidates every importing job.
        let transport = dir.join("transport");
        fs::create_dir_all(&transport)?;
        let scene = fs::read(out.join("Scene.h"))?;
        let header = transport.join("Scene.h");
        if fs::read(&header).as_deref().ok() != Some(&scene) {
            fs::write(header, scene)?;
        }
        let paths = [
            (out.to_owned(), dir.join("product")),
            (modules.canonicalize()?, dir.join("provider")),
        ];
        let jobs = Self {
            dir,
            transport,
            paths,
            _lease,
        };
        for (root, alias) in &jobs.paths {
            if alias.is_symlink() {
                fs::remove_file(alias)?;
            }
            std::os::unix::fs::symlink(root, alias)?;
        }
        Ok(jobs)
    }

    pub fn remap(&self, args: &mut [String]) -> &Path {
        for arg in args {
            for (root, alias) in &self.paths {
                if let Ok(relative) = Path::new(arg).strip_prefix(root) {
                    *arg = alias.join(relative).display().to_string();
                    break;
                }
            }
        }
        &self.dir
    }

    pub fn restore_paths(&self, text: &mut String) {
        for (root, alias) in &self.paths {
            *text = text.replace(alias.to_string_lossy().as_ref(), &root.to_string_lossy());
        }
    }
}

impl Drop for SimulatorJobs {
    fn drop(&mut self) {
        for (_, alias) in &self.paths {
            if alias.is_symlink() {
                let _ = fs::remove_file(alias);
            }
        }
    }
}

pub fn incremental_jobs(
    out: &Path,
    product: &Path,
    sources: std::ops::Range<usize>,
    args: &mut Vec<String>,
) -> Result<(), String> {
    let path = output_map(out, product, &args[sources])
        .map_err(|e| format!("prepare Swift output map: {e}"))?;
    args.retain(|arg| arg != "-whole-module-optimization");
    args.extend(
        [
            "-incremental",
            "-enable-incremental-file-hashing",
            "-enable-batch-mode",
            "-driver-batch-count",
            "8",
            "-j",
            "8",
            "-output-file-map",
        ]
        .map(String::from),
    );
    args.push(path.display().to_string());
    Ok(())
}

// Swift owns the dependency graph. Keep one set of objects and retire the
// graph when a slot would name a different input, including a different app.
fn output_map(out: &Path, product: &Path, sources: &[String]) -> io::Result<PathBuf> {
    let dir = out.join("swift-jobs");
    let path = dir.join("outputs.json");
    let stamps = dir.join("inputs");
    let previous = fs::read_to_string(&stamps).unwrap_or_default();
    let mut old = previous.lines();
    // A generated header can change under the same alias and timestamp.
    // In that case Swift can skip every importing source.
    let mut headers = BTreeMap::new();
    for entry in fs::read_dir(product)? {
        let file = entry?;
        if file.path().extension().is_some_and(|e| e == "h") {
            let bytes = fs::read(file.path())?;
            let name = file.file_name().to_string_lossy().into_owned();
            headers.insert(name, crate::hex(Sha256::digest(bytes).into()));
        }
    }
    let header_stamp = serde_json::to_string(&headers)?;
    let changed = old.next() != Some(&header_stamp);
    let mut hashes = vec![header_stamp];
    let mut map = serde_json::json!({"": {"swift-dependencies": dir.join("master.swiftdeps")}});
    for (i, source) in sources
        .iter()
        .map(Path::new)
        .filter(|p| p.extension().is_some_and(|e| e == "swift"))
        .enumerate()
    {
        // Swift can skip hashing a file whose timestamp was restored.
        let hash = crate::hex(Sha256::digest(fs::read(source)?).into());
        let object = dir.join(format!("{i}.o"));
        if old.next() != Some(hash.as_str()) && object.try_exists()? {
            fs::remove_file(&object)?;
        }
        hashes.push(hash);
        map[source.to_str().ok_or(io::ErrorKind::InvalidData)?] = serde_json::json!({
            "object": object,
            "swift-dependencies": dir.join(format!("{i}.swiftdeps")),
        });
    }
    let bytes = map.to_string();
    if changed || fs::read_to_string(&path).as_ref().ok() != Some(&bytes) {
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir(&dir)?;
        fs::write(&path, bytes)?;
    }
    fs::write(stamps, hashes.join("\n"))?;
    Ok(path)
}

/// Lock a Core target through linking. Swift resolves imports anew at the
/// same path for each app. Only its job cache survives a change of app.
#[cfg(unix)]
pub fn core_slot(
    work: &Path,
    links: &str,
    slots: usize,
) -> std::io::Result<(PathBuf, PathBuf, fs::File)> {
    use std::os::unix::fs::symlink;
    let (slot, guard) = crate::workspace::workspace_with_index(
        &work.join("cores"),
        Sha256::digest(links).into(),
        slots,
        fs::File::open(work)?,
    )?;
    let imports = slot.join("imports");
    let cache = work.join("swift-cache");
    fs::create_dir_all(&cache)?;
    if imports.try_exists()? {
        fs::remove_dir_all(&imports)?;
    }
    fs::create_dir(&imports)?;
    symlink(cache, imports.join("swift-cache"))?;
    Ok((slot, imports, guard))
}

#[cfg(not(unix))]
pub fn core_slot(_: &Path, _: &str, _: usize) -> std::io::Result<(PathBuf, PathBuf, fs::File)> {
    Err(std::io::ErrorKind::Unsupported.into())
}
