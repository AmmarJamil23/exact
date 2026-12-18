use crate::Presenter;
use exact_runner::DataSource;
use std::path::Path;
use std::time::{Instant, SystemTime};

type ReloadStamp = Vec<(std::path::PathBuf, SystemTime, u64)>;

fn mtime(path: &Path) -> Option<ReloadStamp> {
    fn collect(path: &Path, rows: &mut ReloadStamp) {
        let Ok(metadata) = std::fs::metadata(path) else {
            return;
        };
        if metadata.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    collect(&entry.path(), rows);
                }
            }
        } else if let Ok(modified) = metadata.modified() {
            rows.push((path.to_path_buf(), modified, metadata.len()));
        }
    }
    let mut rows = Vec::new();
    collect(path, &mut rows);
    collect(&path.parent()?.join("rust"), &mut rows);
    rows.sort();
    Some(rows)
}

/// A desktop development plan and the stamps of its matching Rust executor.
pub struct LocalPlan {
    path: std::path::PathBuf,
    seen: Option<ReloadStamp>,
}

impl LocalPlan {
    /// Watch for changes after boot, including a missing file appearing.
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            seen: mtime(path),
        }
    }

    /// Offer a changed plan and module together for a restart with state carry.
    pub fn poll<D: DataSource>(&mut self, p: &mut Presenter<D>, data: fn() -> D) {
        let current = mtime(&self.path);
        if current.is_none() || current == self.seen {
            return;
        }
        self.seen = current;
        let Ok(bytes) = std::fs::read(&self.path) else {
            return;
        };
        let started = Instant::now();
        let name = self
            .path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let module = crate::delivery::Module::local(&self.path, p.compat());
        // A held candidate is the presenter's until its hold clears.
        let later = name.clone();
        match module
            .map_err(crate::host::HostError::Asset)
            .and_then(|module| {
                p.reload_with_outcome(&bytes, data(), module, false, move |outcome| {
                    println!("reload of {later}, held: {outcome:?}")
                })
            }) {
            Ok(crate::presenter::ReloadResult::Held(reason)) => {
                println!("reload of {name} held: {reason}")
            }
            Ok(crate::presenter::ReloadResult::Applied(warning)) => println!(
                "reloaded {name} in {:.1} ms{}",
                started.elapsed().as_secs_f64() * 1000.0,
                warning.map(|e| format!(" — {e}")).unwrap_or_default()
            ),
            Err(error) => eprintln!("exact: reload: {error}"),
        }
    }
}
