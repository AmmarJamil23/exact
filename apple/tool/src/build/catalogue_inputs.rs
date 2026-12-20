use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::{cell::RefCell, ffi::OsStr, io, os::unix::fs::MetadataExt};

type Hash = [u8; 32];
const MANIFESTS: &str = ":(glob)**/Cargo.toml";

// Files read across package boundaries that are not implied by the Rust dependency
// graph. Cargo target paths below also cover the sibling image and scene source trees.
fn declared_sources(package: &str) -> &'static [&'static str] {
    match package {
        "exact-apple-session" => &["apple/canvas/commands.rs", "apple/canvas/session.rs"],
        "exact-apple-inputs" | "exact-apple-shown" => &[
            "apple/link_table.rs",
            "apple/transport/carrier.rs",
            "apple/transport/tests/bridge.rs",
        ],
        "exact-apple-transport" => &["apple/link_table.rs", "apple/transport/tests/bridge.rs"],
        "exact-apple-images" | "exact-apple-images-shown" | "exact-apple-vectors" => &[
            "apple/src/observation.rs",
            "apple/src/revision.rs",
            "apple/src/snapshot.rs",
        ],
        "exact-core-plan" => &["modules/packages/clipboard/src/identity.rs"],
        "exact-image-api" => &["engine/api/src/images.rs"],
        "exact-schema" => &[
            "kernel/tables/schema.json",
            "kernel/tables/scale-measured.md",
        ],
        "contract-lower" | "exact-scene" | "exact-scene-images" => &["kernel/tables/schema.json"],
        "contract" => &[
            "canvas/types.d.ts",
            "contract/lib/content.contract",
            "contract/lib/motion.contract",
            "contract/reference/docs/contract-grammar.md",
            "contract/reference/docs/recipes",
            "contract/reference/operations.txt",
            "kernel/tables/schema.json",
            "data/storage.d.ts",
        ],
        _ => &[],
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
    workspace_members: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    source: Option<String>,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    src_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
    features: Vec<String>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
    target: Option<String>,
}

fn locked_packages(
    workspace: &Path,
    bytes: &[u8],
    metadata: &Metadata,
    used: &BTreeSet<&str>,
) -> Result<(Hash, BTreeMap<String, Hash>)> {
    let mut lock: toml::Table = std::str::from_utf8(bytes)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|error| format!("read archive Cargo.lock: {error}"))?;
    let Some(toml::Value::Array(records)) = lock.remove("package") else {
        return Err("archive Cargo.lock lacks its package records".into());
    };
    // An unused patch is outside Cargo's resolved graph. Keep the format and any
    // other lockfile-wide fields until their effects are known.
    if let Some(toml::Value::Table(patch)) = lock.get_mut("patch") {
        patch.remove("unused");
        if patch.is_empty() {
            lock.remove("patch");
        }
    }
    let common = Sha256::digest(toml::to_string(&lock).map_err(|error| error.to_string())?);
    let field = |record: &toml::Table, name| match record.get(name) {
        Some(toml::Value::String(value)) => Ok(value.clone()),
        None if name == "source" => Ok(String::new()),
        _ => Err(format!("archive Cargo.lock package lacks a valid {name}")),
    };
    let mut locked = HashMap::with_capacity(records.len());
    for record in records {
        let toml::Value::Table(record) = record else {
            return Err("invalid Cargo.lock package".into());
        };
        let key = (
            field(&record, "name")?,
            field(&record, "version")?,
            field(&record, "source")?,
        );
        if locked.insert(key, record).is_some() {
            return Err("archive Cargo.lock repeats a package identity".into());
        }
    }
    let mut identities = HashMap::with_capacity(used.len());
    for package in metadata
        .packages
        .iter()
        .filter(|p| used.contains(p.id.as_str()))
    {
        let key = (
            package.name.clone(),
            package.version.clone(),
            package.source.clone().unwrap_or_default(),
        );
        let record = locked.get_mut(&key).ok_or_else(|| {
            format!(
                "resolved archive package {} differs from Cargo.lock",
                package.name
            )
        })?;
        // Metadata supplies resolved edges, including the dependency name, kind and
        // target. The lockfile does not distinguish development edges.
        record.remove("dependencies");
        let serialized = toml::to_string(record).map_err(|error| error.to_string())?;
        let mut hash = Sha256::new();
        frame(&mut hash, serialized.as_bytes());
        hash.update([u8::from(metadata.workspace_members.contains(&package.id))]);
        if package.source.is_none() {
            let path = package
                .manifest_path
                .strip_prefix(workspace)
                .unwrap_or(&package.manifest_path);
            frame(&mut hash, path.as_os_str().as_encoded_bytes());
        }
        identities.insert(package.id.as_str(), Hash::from(hash.finalize()));
    }
    let mut records = BTreeMap::new();
    for node in metadata
        .resolve
        .nodes
        .iter()
        .filter(|n| used.contains(n.id.as_str()))
    {
        let mut hash = Sha256::new();
        let id_hash = |id| {
            identities
                .get(id)
                .ok_or("resolved archive dependency lacks an identity")
        };
        hash.update(id_hash(node.id.as_str())?);
        let mut features: Vec<_> = node.features.iter().map(String::as_str).collect();
        features.sort_unstable();
        features.dedup();
        hash.update((features.len() as u64).to_le_bytes());
        for feature in features {
            frame(&mut hash, feature.as_bytes());
        }
        let mut edges = Vec::new();
        for dep in &node.deps {
            for kind in dep
                .dep_kinds
                .iter()
                .filter(|k| k.kind.as_deref() != Some("dev"))
            {
                edges.push((
                    dep.name.as_str(),
                    id_hash(dep.pkg.as_str())?,
                    kind.kind.as_deref(),
                    kind.target.as_deref(),
                ));
            }
        }
        edges.sort_unstable();
        edges.dedup();
        for (name, package, kind, target) in edges {
            hash.update(package);
            frame(&mut hash, name.as_bytes());
            frame(&mut hash, kind.unwrap_or("").as_bytes());
            frame(&mut hash, target.unwrap_or("").as_bytes());
        }
        records.insert(node.id.clone(), Hash::from(hash.finalize()));
    }
    Ok((common.into(), records))
}

#[derive(Default)]
pub(super) struct Snapshot {
    files: BTreeMap<PathBuf, Option<FileState>>,
    library_directories: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    listing: Option<(Vec<String>, String)>,
    manifests: BTreeSet<String>,
}

#[derive(PartialEq, Eq)]
struct FileState {
    identity: (u64, u64),
    changed: (i64, i64),
    modified: (i64, i64),
    size: u64,
    link: (u64, u64, i64, i64),
    #[cfg(target_os = "linux")]
    digest: Option<Hash>,
}

// Linux can stamp two writes with the same ctime tick. Only inputs still
// inside the timestamp window at watch time need a content comparison.
// Keep that choice through verification even if the build takes minutes.
#[cfg(target_os = "linux")]
fn recent_digest(
    path: &Path,
    meta: &fs::Metadata,
    before: Option<&FileState>,
) -> io::Result<Option<Hash>> {
    if !meta.is_file() {
        return Ok(None);
    }
    let compare = before.map_or_else(
        || {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            meta.ctime() >= now.as_secs() as i64 - 1
        },
        |state| state.digest.is_some(),
    );
    if !compare {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(Some(hash.finalize().into()))
}

fn file_state(path: &Path, _before: Option<&FileState>) -> io::Result<Option<FileState>> {
    let metadata = fs::symlink_metadata(path).and_then(|entry| {
        let target = entry.is_symlink().then(|| fs::metadata(path)).transpose()?;
        Ok((entry, target))
    });
    let (entry, target) = match metadata {
        Ok(pair) => pair,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = target.as_ref().unwrap_or(&entry);
    Ok(Some(FileState {
        identity: (meta.dev(), meta.ino()),
        changed: (meta.ctime(), meta.ctime_nsec()),
        modified: (meta.mtime(), meta.mtime_nsec()),
        size: meta.len(),
        link: (entry.dev(), entry.ino(), entry.ctime(), entry.ctime_nsec()),
        #[cfg(target_os = "linux")]
        digest: recent_digest(path, meta, _before)?,
    }))
}

impl Snapshot {
    pub(super) fn watch(&mut self, path: &Path) -> io::Result<()> {
        if !self.files.contains_key(path) {
            self.files.insert(path.to_owned(), file_state(path, None)?);
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<()> {
        if let Some((args, before)) = &self.listing {
            let after = run("git", args)?;
            self.verify_manifests(&after)?;
            if after != *before {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        self.verify_library_directories(self.library_directories.keys())?;
        self.verify_files(self.files.keys())
    }

    fn verify_library_directories<'a>(
        &self,
        directories: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<()> {
        for directory in directories {
            let after = library_paths(directory)
                .map_err(|error| format!("{error}; rerun its publisher"))?;
            if after != self.library_directories[directory] {
                return Err(format!(
                    "Rust library directory {} changed; rerun its publisher",
                    directory.display()
                )
                .into());
            }
        }
        Ok(())
    }

    fn verify_manifests(&self, listing: &str) -> Result<()> {
        let mut seen = HashSet::with_capacity(self.manifests.len());
        let same = listed_manifests(listing).all(|m| {
            seen.insert(m);
            self.manifests.contains(m)
        });
        if !same || seen.len() != self.manifests.len() {
            return Err("the archive manifest list changed; rerun its publisher".into());
        }
        Ok(())
    }

    fn verify_files<'a>(&self, files: impl IntoIterator<Item = &'a PathBuf>) -> Result<()> {
        if let Some(file) = self.changed(files)? {
            return Err(format!(
                "archive input {} changed; rerun its publisher",
                file.display()
            )
            .into());
        }
        Ok(())
    }

    /// Find the first changed input, including same-size rewrites with restored modification times.
    fn changed<'a>(
        &self,
        files: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<Option<&'a PathBuf>> {
        for file in files {
            let after = file_state(file, self.files[file].as_ref())
                .map_err(|error| format!("check archive input {}: {error}", file.display()))?;
            if after != self.files[file] {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub(super) fn first_changed(&self) -> Result<Option<PathBuf>> {
        Ok(self.changed(self.files.keys())?.cloned())
    }

    /// The watched files that were present when watched.
    pub(super) fn present(&self) -> impl Iterator<Item = &Path> {
        (self.files.iter()).filter_map(|(path, state)| state.as_ref().map(|_| path.as_path()))
    }

    #[cfg(test)]
    pub(super) fn watched(&self) -> usize {
        self.files.len()
    }
}

pub(super) struct Settings {
    pub(super) hash: Hash,
    pub(super) bypass: Option<&'static str>,
    wrapper: Vec<u8>,
    sysroot: PathBuf,
    host: String,
}

#[derive(Default)]
pub(super) struct Inputs {
    common: Hash,
    pub(super) bypass: Option<&'static str>,
    pub(super) snapshot: Snapshot,
    pub(super) loader: Vec<PathBuf>,
    pub(super) wrapper: Vec<u8>,
    packages: BTreeMap<String, ArchiveInputs>,
    covered: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    common_files: BTreeSet<PathBuf>,
    shared_watch: Vec<PathBuf>,
    exempt: Vec<PathBuf>,
    host_library_directory: Option<PathBuf>,
    targets: BTreeMap<String, (Hash, Option<PathBuf>)>,
    source_roots: BTreeSet<PathBuf>,
    source_owners: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct ArchiveInputs {
    hash: Hash,
    roots: BTreeSet<PathBuf>,
    watch: Vec<PathBuf>,
    listing: Option<(Vec<String>, Hash)>,
}

fn cargo_metadata(recipe: &[String], loader: &[PathBuf]) -> Result<Metadata> {
    let mut args = strings(&["metadata", "--locked", "--offline", "--format-version", "1"]);
    if let Some(manifest) = flag(recipe, "--manifest-path") {
        args.extend(strings(&["--manifest-path", manifest]));
    }
    // The release config is checked to contain only compiler and profile settings.
    for config in
        recipe_configs(recipe).filter(|config| *config != RELEASE_CONFIG && !only_rustflags(config))
    {
        args.extend(strings(&["--config", config]));
    }
    let mut metadata: Metadata = serde_json::from_str(&run_catalogue_tool("cargo", &args, loader)?)
        .map_err(|error| error.to_string())?;
    for package in &mut metadata.packages {
        for target in &mut package.targets {
            let path = &target.src_path;
            let normalized = audit::normalize(path);
            if path != &normalized && path.canonicalize().ok() == normalized.canonicalize().ok() {
                target.src_path = normalized;
            }
        }
    }
    Ok(metadata)
}

fn local_path<'a>(workspace: &Path, file: &'a Path) -> Option<&'a Path> {
    let relative = file.strip_prefix(workspace).ok()?;
    if relative
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return None;
    }
    file.canonicalize()
        .ok()?
        .starts_with(workspace)
        .then_some(relative)
}

impl Inputs {
    #[cfg(test)]
    pub(super) fn fixture(package: &str, target: &str, files: &[&Path]) -> Self {
        let mut inputs = Self::default();
        for &file in files {
            inputs.snapshot.watch(file).unwrap();
            inputs.common_files.insert(file.to_owned());
            inputs.shared_watch.push(file.to_owned());
        }
        inputs
            .packages
            .insert(package.into(), ArchiveInputs::default());
        inputs.targets.insert(target.into(), ([0; 32], None));
        inputs
    }

    pub(super) fn load(
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self> {
        Self::load_from(
            &root(),
            sdk,
            packages,
            targets,
            recipes,
            read,
            cargo_metadata,
        )
    }

    fn load_from(
        workspace: &Path,
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> io::Result<Vec<u8>>,
        resolve: impl FnOnce(&[String], &[PathBuf]) -> Result<Metadata>,
    ) -> Result<Self> {
        let snapshot = RefCell::new(Snapshot::default());
        let watch = |path: &Path| snapshot.borrow_mut().watch(path);
        let read_file = |path: &Path| {
            watch(path)?;
            read(path)
        };
        let cargo_home = cargo_home(workspace);
        let loader = compiler_loader();
        let Settings {
            hash: common,
            mut bypass,
            wrapper,
            sysroot,
            host,
        } = settings(workspace, sdk, &read_file, cargo_home.clone(), &loader)?;
        // The resolver watches the root manifest, but the key only includes its projection.
        let root_manifest = workspace.join("Cargo.toml");
        let common_files = snapshot
            .borrow()
            .present()
            .filter(|&path| path != root_manifest)
            .map(Path::to_owned)
            .collect();
        let exempt = std::iter::once(sysroot.clone())
            .chain(cargo_home.map(|home| home.join("registry/src")))
            .filter_map(|directory| directory.canonicalize().ok())
            .collect();
        let representative = recipes.first().ok_or("Apple catalogue has no recipes")?;
        // Inline Rust flags select Rust code after dependency resolution.
        fn resolution(recipe: &[String]) -> Vec<&str> {
            recipe_configs(recipe)
                .filter(|config| !only_rustflags(config))
                .collect()
        }
        let configs = resolution(representative);
        bypass = bypass.or_else(|| recipes.iter().find_map(|recipe| recipe_bypass(recipe)));
        if configs.iter().any(|&c| c != RELEASE_CONFIG)
            || recipes.iter().any(|recipe| resolution(recipe) != configs)
        {
            bypass = bypass.or(Some("unkeyed recipe Cargo configuration"));
        }
        // Watch the resolver's lockfile for races. A compiler record that reads
        // the whole lockfile keeps that archive local.
        let lock = read_file(&workspace.join("Cargo.lock"))
            .map_err(|e| format!("read Cargo.lock: {e}"))?;
        let mut shared_watch: Vec<_> = snapshot.borrow().files.keys().cloned().collect();
        if bypass.is_some() {
            return Ok(Self {
                common,
                bypass,
                snapshot: snapshot.into_inner(),
                loader,
                wrapper,
                common_files,
                shared_watch,
                exempt,
                ..Self::default()
            });
        }
        // Resolution can read an unreached member's manifest as well as the
        // manifests in any one archive's closure.
        let manifests = run("git", &source_args(workspace, [Path::new(MANIFESTS)]))?;
        let manifests: BTreeSet<_> = listed_manifests(&manifests).map(str::to_owned).collect();
        let mut resolver_files: Vec<_> = manifests.iter().map(|n| workspace.join(n)).collect();
        resolver_files.push(workspace.join("Cargo.lock"));
        for path in &resolver_files {
            watch(path)
                .map_err(|error| format!("watch archive input {}: {error}", path.display()))?;
        }
        shared_watch.extend(resolver_files.iter().cloned());
        shared_watch.sort();
        shared_watch.dedup();
        snapshot.borrow_mut().manifests = manifests;
        let metadata = resolve(representative, &loader)?;
        let nodes: HashMap<_, _> = metadata
            .resolve
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), &n.deps))
            .collect();
        let mut roots = BTreeSet::new();
        let mut outside = BTreeSet::new();
        let mut local = BTreeMap::new();
        for package in metadata
            .packages
            .iter()
            .filter(|package| package.source.is_none())
        {
            match local_path(workspace, &package.manifest_path).and_then(Path::parent) {
                Some(directory) => {
                    if !snapshot.borrow().files.contains_key(&package.manifest_path) {
                        bypass = bypass.or(Some("Cargo manifest absent from resolution snapshot"));
                    }
                    local.insert(directory, package);
                }
                None => {
                    outside.insert(package.id.as_str());
                }
            }
        }
        let owners: BTreeSet<_> = local.keys().map(|path| path.to_path_buf()).collect();
        let mut paths = BTreeMap::new();
        let mut required = BTreeMap::new();
        for (&owner, package) in &local {
            let mut inputs = BTreeSet::from([owner]);
            let mut files = vec![package.manifest_path.as_path()];
            inputs.extend(declared_sources(&package.name).iter().map(Path::new));
            // Vectors and image scene targets are declared in one crate and written in another.
            for target in &package.targets {
                let builds = |k: &String| {
                    matches!(
                        k.as_str(),
                        "lib" | "rlib" | "staticlib" | "custom-build" | "proc-macro"
                    )
                };
                if !target.kind.iter().any(builds) {
                    continue;
                }
                let Some(path) = local_path(workspace, &target.src_path) else {
                    outside.insert(package.id.as_str());
                    continue;
                };
                files.push(&target.src_path);
                if !path.starts_with(owner) {
                    let parent = path.parent().unwrap();
                    let dir = parent
                        .ancestors()
                        .find(|d| owners.contains(*d))
                        .unwrap_or(parent);
                    inputs.insert(dir);
                }
            }
            paths.insert(package.id.as_str(), inputs);
            required.insert(package.id.as_str(), files);
        }
        let registry: HashMap<_, _> = metadata
            .packages
            .iter()
            .filter(|p| p.source.is_some())
            .map(|p| (p.id.as_str(), p.manifest_path.parent().unwrap()))
            .collect();
        let mut registry_inputs = BTreeMap::new();
        let covered = RefCell::new(BTreeMap::<PathBuf, BTreeSet<PathBuf>>::new());
        let registry_directories = RefCell::new(BTreeMap::new());
        let mut closures = BTreeMap::new();
        for package in packages {
            let id = metadata
                .packages
                .iter()
                .find(|candidate| candidate.name == *package && candidate.source.is_none())
                .ok_or_else(|| format!("missing archive package {package}"))?
                .id
                .as_str();
            let mut pending = vec![id];
            let mut selected = BTreeSet::new();
            let mut inputs = BTreeSet::<&Path>::new();
            while let Some(id) = pending.pop() {
                if !selected.insert(id) {
                    continue;
                }
                if outside.contains(id) {
                    bypass = bypass.or(Some("Cargo dependency or target outside the workspace"));
                }
                if let Some(paths) = paths.get(id) {
                    inputs.extend(paths.iter().copied());
                } else if !outside.contains(id) && !registry_inputs.contains_key(id) {
                    let directory = registry.get(id).ok_or("archive dependency lacks sources")?;
                    let read = |path: &Path| {
                        let data = read_file(path)?;
                        covered
                            .borrow_mut()
                            .entry(path.to_owned())
                            .or_default()
                            .insert(directory.to_path_buf());
                        Ok(data)
                    };
                    let watch_directory = |path: &Path| {
                        watch(path)?;
                        registry_directories
                            .borrow_mut()
                            .insert(path.to_path_buf(), directory.to_path_buf());
                        Ok(())
                    };
                    registry_inputs
                        .insert(id, external_sources(directory, &read, &watch_directory)?);
                }
                for dep in *nodes.get(id).ok_or("missing archive dependency node")? {
                    if dep
                        .dep_kinds
                        .iter()
                        .any(|k| k.kind.as_deref() != Some("dev"))
                    {
                        pending.push(dep.pkg.as_str());
                    }
                }
            }
            roots.extend(inputs.iter().map(|path| path.to_path_buf()));
            closures.insert(package.to_string(), (selected, inputs));
        }
        let used = closures
            .values()
            .flat_map(|(selected, _)| selected.iter().copied())
            .collect();
        let (lock_format, locked) = locked_packages(workspace, &lock, &metadata, &used)?;
        let listing = source_list(workspace, &roots)?;
        let inputs = hash_sources(workspace, &roots, &owners, &listing.1, &read_file, &covered)?;
        let mut snapshot = snapshot.into_inner();
        snapshot.verify_manifests(&listing.1)?;
        snapshot.verify_files(&resolver_files)?;
        let covered = covered.into_inner();
        let mut watched_by_root = HashMap::<_, Vec<_>>::new();
        for (path, dir) in registry_directories.into_inner() {
            watched_by_root.entry(dir).or_default().push(path);
        }
        for (path, groups) in &covered {
            for group in groups {
                watched_by_root
                    .entry(group.clone())
                    .or_default()
                    .push(path.clone());
            }
        }
        if closures.values().any(|(selected, _)| {
            selected
                .iter()
                .filter_map(|id| required.get(id))
                .flatten()
                .any(|file| {
                    !covered.contains_key(*file)
                        || !snapshot.files.get(*file).is_some_and(Option::is_some)
                })
        }) {
            bypass = bypass.or(Some("Cargo dependency or target absent from keyed sources"));
        }
        let packages = closures
            .into_iter()
            .map(|(package, (selected, paths))| {
                let mut hash = Sha256::new();
                let mut covered_roots = BTreeSet::new();
                let mut resolved = BTreeSet::new();
                for id in selected {
                    resolved.insert(locked[id]);
                    if let Some(digest) = registry_inputs.get(id) {
                        frame(&mut hash, id.as_bytes());
                        hash.update(digest);
                        covered_roots.insert(registry[id].to_owned());
                    }
                }
                for record in resolved {
                    hash.update(record);
                }
                for &path in &paths {
                    frame(&mut hash, path.as_os_str().as_encoded_bytes());
                    hash.update(inputs[path]);
                    covered_roots.insert(path.to_owned());
                }
                let mut watch: Vec<_> = covered_roots
                    .iter()
                    .filter_map(|root| watched_by_root.get(root))
                    .flatten()
                    .cloned()
                    .collect();
                watch.sort_unstable();
                watch.dedup();
                let listing = (!paths.is_empty()).then(|| {
                    let roots_iter = paths.iter().copied().chain([Path::new(MANIFESTS)]);
                    let scoped = scope_sources(&listing.1, &roots, &owners, &covered_roots);
                    (source_args(workspace, roots_iter), scoped)
                });
                let inputs = ArchiveInputs {
                    hash: hash.finalize().into(),
                    roots: covered_roots,
                    watch,
                    listing,
                };
                (package, inputs)
            })
            .collect();
        snapshot.listing = Some(listing);
        let libraries = |target: &str, snapshot: &mut Snapshot| -> Result<_> {
            let path = sysroot.join("lib/rustlib").join(target).join("lib");
            let hash = target_libraries(&path, snapshot)
                .map_err(|e| format!("read Rust libraries for {target}: {e}"))?;
            Ok((hash, path))
        };
        let (host_libraries, host_library_directory) = libraries(&host, &mut snapshot)?;
        let targets = targets
            .iter()
            .map(|&target| {
                let digest = if target == host {
                    (host_libraries, None)
                } else {
                    let (h, dir) = libraries(target, &mut snapshot)?;
                    (h, Some(dir))
                };
                Ok((target.into(), digest))
            })
            .collect::<Result<_>>()?;
        let mut hash = Sha256::new();
        hash.update(common);
        hash.update(lock_format);
        hash.update(host_libraries);
        Ok(Self {
            common: hash.finalize().into(),
            bypass,
            snapshot,
            loader,
            wrapper,
            packages,
            covered,
            common_files,
            shared_watch,
            exempt,
            host_library_directory: Some(host_library_directory),
            targets,
            source_roots: roots,
            source_owners: owners,
        })
    }

    pub(super) fn key(&self, package: &str, target: &str, args: &[String]) -> String {
        if self.bypass.is_some() {
            return archive_key(&self.common, &[0; 32], args);
        }
        let mut hash = Sha256::new();
        hash.update(self.packages[package].hash);
        hash.update(self.targets[target].0);
        archive_key(&self.common, &hash.finalize().into(), args)
    }

    pub(super) fn covers(&self, package: &str, path: &Path) -> bool {
        self.common_files.contains(path)
            || self.covered.get(path).is_some_and(|roots| {
                !roots.is_disjoint(&self.packages[package].roots)
                    && self.snapshot.files.get(path).is_some_and(Option::is_some)
            })
            || self.exempt.iter().any(|root| {
                path.starts_with(root)
                    && path.canonicalize().is_ok_and(|path| path.starts_with(root))
            })
    }

    pub(super) fn verify_archive(&self, package: &str, target: &str) -> Result<()> {
        let package = &self.packages[package];
        if let Some((args, before)) = &package.listing {
            let files = run("git", args)?;
            self.snapshot.verify_manifests(&files)?;
            if scope_sources(
                &files,
                &self.source_roots,
                &self.source_owners,
                &package.roots,
            ) != *before
            {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        let libs = self
            .host_library_directory
            .iter()
            .chain(self.targets[target].1.iter());
        self.snapshot.verify_library_directories(libs.clone())?;
        let lib_files = libs.flat_map(|dir| &self.snapshot.library_directories[dir]);
        self.snapshot.verify_files(
            self.shared_watch
                .iter()
                .chain(lib_files)
                .chain(&package.watch),
        )
    }
}

pub(super) fn frame(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

pub(super) fn archive_key(common: &Hash, sources: &Hash, args: &[String]) -> String {
    let mut hash = Sha256::new();
    hash.update(common);
    hash.update(sources);
    for argument in args {
        frame(&mut hash, argument.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn source_args<'a>(workspace: &Path, roots: impl IntoIterator<Item = &'a Path>) -> Vec<String> {
    let mut args = strings(&[
        "-C",
        &workspace.display().to_string(),
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.into_iter().map(|p| p.display().to_string()));
    args
}

fn source_list(workspace: &Path, roots: &BTreeSet<PathBuf>) -> Result<(Vec<String>, String)> {
    let args = source_args(
        workspace,
        roots
            .iter()
            .map(PathBuf::as_path)
            .chain([Path::new(MANIFESTS)]),
    );
    Ok((args.clone(), run("git", &args)?))
}

fn listed_manifests(listing: &str) -> impl Iterator<Item = &str> {
    listing
        .split_terminator('\0')
        .filter(|name| Path::new(name).file_name() == Some(OsStr::new("Cargo.toml")))
}

fn source_groups<'a>(
    name: &'a str,
    roots: &HashSet<&Path>,
    owners: &HashSet<&Path>,
    cache: &mut Option<(&'a [u8], Option<&'a Path>, bool)>,
) -> [Option<&'a Path>; 2] {
    let path = Path::new(name);
    let find = |p: &'a Path| {
        p.ancestors()
            .find(|a| owners.contains(a) || roots.contains(a))
    };
    let excluded = |s: &OsStr| matches!(s.to_str(), Some("tests" | "benches" | "target"));
    let (owner, dir_excl) = if owners.contains(path) || roots.contains(path) {
        (roots.contains(path).then_some(path), false)
    } else {
        let dir = path.parent().unwrap_or_else(|| Path::new(""));
        let key = dir.as_os_str().as_encoded_bytes();
        match *cache {
            Some((k, o, e)) if k == key => (o, e),
            _ => {
                let o = find(dir).filter(|o| roots.contains(o));
                let e = dir.components().any(|c| excluded(c.as_os_str()));
                *cache = Some((key, o, e));
                (o, e)
            }
        }
    };
    let primary = owner.filter(|o| {
        (*o != Path::new("apple")
            || path.starts_with("apple/src")
            || matches!(name, "apple/Cargo.toml" | "apple/link_table.rs"))
            && (*o == path
                || (!dir_excl
                    && !path.file_name().is_some_and(excluded)
                    && !name.ends_with("_tests.rs")))
    });
    let parent = primary
        .filter(|o| *o == path)
        .and_then(Path::parent)
        .and_then(find)
        .filter(|p| roots.contains(p));
    [primary, parent]
}

fn path_set(set: &BTreeSet<PathBuf>) -> HashSet<&Path> {
    set.iter().map(PathBuf::as_path).collect()
}

fn sorted_unique(files: &str) -> Vec<&str> {
    let mut names: Vec<&str> = files.split_terminator('\0').collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn scope_sources(
    files: &str,
    roots: &BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
    scope: &BTreeSet<PathBuf>,
) -> Hash {
    let (root_set, owner_set, scope_set) = (path_set(roots), path_set(owners), path_set(scope));
    let (mut cache, mut hash) = (None, Sha256::new());
    for name in sorted_unique(files) {
        if source_groups(name, &root_set, &owner_set, &mut cache)
            .into_iter()
            .flatten()
            .any(|g| scope_set.contains(g))
        {
            frame(&mut hash, name.as_bytes());
        }
    }
    hash.finalize().into()
}

fn hash_sources(
    workspace: &Path,
    roots: &BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
    files: &str,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    covered: &RefCell<BTreeMap<PathBuf, BTreeSet<PathBuf>>>,
) -> Result<BTreeMap<PathBuf, Hash>> {
    let (root_set, owner_set) = (path_set(roots), path_set(owners));
    let mut hashes: BTreeMap<_, _> = roots.iter().map(|p| (p.clone(), Sha256::new())).collect();
    let mut cache = None;
    for name in sorted_unique(files) {
        let groups = source_groups(name, &root_set, &owner_set, &mut cache);
        if groups[0].is_none() && groups[1].is_none() {
            continue;
        }
        let file = workspace.join(name);
        // Track absent files too. Restoring one need not change the Git listing.
        let mut covered = covered.borrow_mut();
        let watched = covered.entry(file.clone()).or_default();
        match read(&file) {
            Ok(bytes) => {
                for group in groups.into_iter().flatten() {
                    watched.insert(group.to_owned());
                    let hash = hashes.get_mut(group).unwrap();
                    frame(hash, name.as_bytes());
                    frame(hash, &bytes);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                watched.extend(groups.into_iter().flatten().map(Path::to_owned));
            }
            Err(e) => return Err(format!("read archive input {name}: {e}").into()),
        }
    }
    Ok(hashes
        .into_iter()
        .map(|(p, h)| (p, h.finalize().into()))
        .collect())
}

fn external_sources(
    directory: &Path,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    watch: &impl Fn(&Path) -> io::Result<()>,
) -> Result<Hash> {
    fn visit(
        root: &Path,
        dir: &Path,
        files: &mut Vec<PathBuf>,
        watch: &impl Fn(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        watch(dir)?;
        for entry in dir.read_dir()? {
            let entry = entry?;
            if matches!(
                entry.file_name().to_str(),
                Some(".git" | ".cargo-ok" | "target")
            ) {
                continue;
            }
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                visit(root, &path, files, watch)?;
            } else {
                files.push(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
        Ok(())
    }
    let mut paths = Vec::new();
    visit(directory, directory, &mut paths, watch)
        .map_err(|e| format!("list archive dependencies: {e}"))?;
    paths.sort_unstable();
    let mut hash = Sha256::new();
    for file in paths {
        frame(&mut hash, file.as_os_str().as_encoded_bytes());
        let bytes = read(&directory.join(&file))
            .map_err(|e| format!("read archive dependency {}: {e}", file.display()))?;
        frame(&mut hash, &bytes);
    }
    Ok(hash.finalize().into())
}

pub(super) fn settings(
    workspace: &Path,
    sdk: &str,
    read: &impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    cargo_home: Option<PathBuf>,
    loader: &[PathBuf],
) -> Result<Settings> {
    let mut hash = Sha256::new();
    frame(&mut hash, b"apple-archive-v6");
    let mut release = Vec::new();
    let mut wrapper = Vec::new();
    for file in [
        "Cargo.toml",
        "rust-toolchain.toml",
        RELEASE_CONFIG,
        REMAP_WRAPPER,
    ] {
        frame(&mut hash, file.as_bytes());
        let bytes = read(&workspace.join(file)).map_err(|e| format!("read {file}: {e}"))?;
        if file == "Cargo.toml" {
            // Reached packages carry workspace membership. The audit rejects direct reads.
            frame(&mut hash, root_manifest_input(&bytes)?.as_bytes());
        } else {
            frame(&mut hash, &bytes);
        }
        if file == RELEASE_CONFIG {
            release = bytes;
        } else if file == REMAP_WRAPPER {
            wrapper = bytes;
        }
    }
    let xcrun = |args: &[&str]| sdk_tool("xcrun", &strings(args));
    let tool = |bin, args: &[&str]| run_catalogue_tool(bin, &strings(args), loader);
    let sdk_path = xcrun(&["--sdk", sdk, "--show-sdk-path"])?;
    let sysroot = tool("rustc", &["--print", "sysroot"])?;
    let rustc = tool("rustc", &["-vV"])?;
    let host = rustc
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("rustc did not report its host target")?
        .to_owned();
    let tool_roots = [Path::new(&sysroot), Path::new(&sdk_path)];
    let mut bypass = config_bypass(&release, tool_roots, true);
    for identity in [
        tool("cargo", &["-V", "-v"])?,
        rustc,
        sysroot.clone(),
        xcrun(&["--sdk", sdk, "--show-sdk-build-version"])?,
        xcrun(&["--sdk", sdk, "clang", "--version"])?,
        sdk_path.clone(),
    ] {
        frame(&mut hash, identity.as_bytes());
    }
    let sdk_settings = Path::new(&sdk_path).join("SDKSettings.json");
    frame(&mut hash, &read(&sdk_settings).map_err(|e| e.to_string())?);
    let mut vars: Vec<_> = std::env::vars_os().collect();
    vars.sort_unstable();
    for (name, value) in vars {
        bypass = bypass.or_else(|| environment_bypass(&name, &value, tool_roots));
        if name == LOADER {
            let toolchain_lib = Path::new(&sysroot).join("lib");
            let host_lib = toolchain_lib.join("rustlib").join(&host).join("lib");
            // Cargo adds these two directories to its test processes.
            let toolchain_loaders = [toolchain_lib, host_lib];
            for path in loader
                .iter()
                .filter(|path| !toolchain_loaders.contains(path))
            {
                frame(&mut hash, name.as_encoded_bytes());
                frame(&mut hash, path.as_os_str().as_encoded_bytes());
                // A caller's library can affect the compiler and can change in place.
                bypass = bypass.or(Some("external dynamic loader directory"));
            }
        } else if build_environment(&name) {
            frame(&mut hash, name.as_encoded_bytes());
            frame(&mut hash, value.as_encoded_bytes());
            let selected = Path::new(&value);
            if bypass.is_none() && selected.is_absolute() && selected.is_file() {
                frame(
                    &mut hash,
                    &read(selected).map_err(|e| format!("read compiler input: {e}"))?,
                );
            }
        }
    }
    for (depth, dir) in workspace
        .ancestors()
        .enumerate()
        .map(|(d, p)| (Some(d), p.join(".cargo")))
        .filter(|(_, p)| Some(p) != cargo_home.as_ref())
        .chain(cargo_home.clone().map(|p| (None, p)))
    {
        for file in ["config", "config.toml"] {
            match read(&dir.join(file)) {
                Ok(bytes) => {
                    match depth {
                        Some(d) => frame(&mut hash, &(d as u64).to_le_bytes()),
                        None => frame(&mut hash, b"user"),
                    }
                    frame(&mut hash, file.as_bytes());
                    frame(&mut hash, &bytes);
                    bypass = bypass.or_else(|| config_bypass(&bytes, tool_roots, false));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("read Cargo configuration: {e}").into()),
            }
        }
    }
    if let Some(reason) = bypass {
        frame(&mut hash, reason.as_bytes());
        frame(&mut hash, workspace.as_os_str().as_encoded_bytes());
    }
    Ok(Settings {
        hash: hash.finalize().into(),
        bypass,
        wrapper,
        sysroot: sysroot.into(),
        host,
    })
}

fn only_rustflags(config: &str) -> bool {
    if !config.starts_with("build.rustflags=") {
        return false;
    }
    config.parse::<toml::Table>().is_ok_and(|table| {
        table.len() == 1
            && table
                .get("build")
                .and_then(toml::Value::as_table)
                .is_some_and(|build| build.len() == 1 && build.contains_key("rustflags"))
    })
}

fn response_file_flags(value: &str) -> bool {
    value
        .split(|ch: char| {
            ch.is_whitespace() || matches!(ch, '\u{1f}' | '\'' | '"' | '[' | ']' | ',' | '=')
        })
        .any(|argument| argument.starts_with('@') && argument.len() > 1)
}

fn flags_bypass(value: &str) -> Option<&'static str> {
    if response_file_flags(value) {
        Some("response file flags")
    } else if profile_flags(value) {
        Some("profile-guided flags")
    } else {
        None
    }
}

pub(super) fn recipe_bypass(args: &[String]) -> Option<&'static str> {
    if args.iter().any(|a| response_file_flags(a)) {
        Some("response file flags")
    } else if recipe_configs(args).any(|c| c.starts_with("build.build-dir=")) {
        Some("external Cargo build directory")
    } else {
        args.iter()
            .any(|a| profile_flags(a))
            .then_some("profile-guided flags")
    }
}

fn profile_flags(value: &str) -> bool {
    [
        "profile-use",
        "profile-generate",
        "profile-instr-use",
        "profile-instr-generate",
        "profile-sample-use",
        "sample-profile",
        "auto-profile",
        "llvm-profdata",
    ]
    .iter()
    .any(|flag| value.contains(flag))
}

fn outside_toolchain(value: &OsStr, tool_roots: [&Path; 2]) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        || !path
            .canonicalize()
            .is_ok_and(|canonical| tool_roots.iter().any(|root| canonical.starts_with(root)))
}

pub(super) fn environment_bypass(
    name: &OsStr,
    value: &OsStr,
    tool_roots: [&Path; 2],
) -> Option<&'static str> {
    let name = name.to_str()?;
    match name {
        "RUSTC_WRAPPER"
        | "RUSTC_WORKSPACE_WRAPPER"
        | "CARGO_BUILD_RUSTC_WRAPPER"
        | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER" => Some("compiler wrapper"),
        "RUSTC" | "CARGO_BUILD_RUSTC" if outside_toolchain(value, tool_roots) => {
            Some("compiler outside the toolchain or SDK")
        }
        name if name.starts_with("CARGO_TARGET_")
            && name.ends_with("_LINKER")
            && outside_toolchain(value, tool_roots) =>
        {
            Some("linker outside the toolchain or SDK")
        }
        "ICU4X_DATA_DIR" => Some("external ICU data directory"),
        "CARGO_BUILD_BUILD_DIR" => Some("external Cargo build directory"),
        _ if build_environment(OsStr::new(name)) => flags_bypass(&value.to_string_lossy()),
        _ => None,
    }
}

fn config_bypass(bytes: &[u8], tool_roots: [&Path; 2], release: bool) -> Option<&'static str> {
    let Some(config) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return Some("unreadable Cargo configuration");
    };
    if config.contains_key("include") || config.contains_key("env") {
        return Some("Cargo configuration adds files or environment");
    }
    if !release && config.contains_key("paths") {
        return Some("Cargo configuration overrides dependency paths");
    }
    let build = config.get("build").and_then(toml::Value::as_table);
    if release && build.is_none() {
        return Some("compiler wrapper");
    }
    if release
        && (config.keys().any(|key| key != "build" && key != "profile")
            || build.is_some_and(|build| {
                build
                    .keys()
                    .any(|key| key != "rustflags" && key != "rustc-wrapper")
            }))
    {
        return Some("release configuration may change Cargo metadata");
    }
    let external = |table: &toml::Table, key| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .is_some_and(|v| outside_toolchain(OsStr::new(v), tool_roots))
    };
    if let Some(build) = build {
        if build.contains_key("build-dir") {
            return Some("external Cargo build directory");
        }
        let wrapper = build.get("rustc-wrapper");
        if (release && wrapper.and_then(toml::Value::as_str) != Some("device/remap-rustc"))
            || (!release && wrapper.is_some())
            || build.contains_key("rustc-workspace-wrapper")
        {
            return Some("compiler wrapper");
        }
        if external(build, "rustc") {
            return Some("compiler outside the toolchain or SDK");
        }
    }
    let targets = config
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::values)
        .filter_map(toml::Value::as_table);
    for section in targets.chain(build) {
        if external(section, "linker") {
            return Some("linker outside the toolchain or SDK");
        }
        if let Some(reason) = section
            .get("rustflags")
            .and_then(|v| flags_bypass(&v.to_string()))
        {
            return Some(reason);
        }
    }
    None
}

fn cargo_home(workspace: &Path) -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|path| PathBuf::from(path).join(".cargo")))
        .map(|path| workspace.join(path))
}

pub(super) const LOADER: &str = "DYLD_FALLBACK_LIBRARY_PATH";

pub(super) fn compiler_loader() -> Vec<PathBuf> {
    let Some(value) = std::env::var_os(LOADER) else {
        return Vec::new();
    };
    let workspace = root();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .or_else(|| std::env::var_os("CARGO_BUILD_TARGET_DIR"))
        .map(|path| workspace.join(path));
    let dispatcher = std::env::var_os("EXACT_HOURLY_GUARD_ROOT").map(|path| Dispatcher {
        target: PathBuf::from(path).join("target"),
        executable: std::env::current_exe().ok(),
    });
    loader_paths(&workspace, target.as_deref(), &value, dispatcher)
}

struct Dispatcher {
    target: PathBuf,
    executable: Option<PathBuf>,
}

fn loader_paths(
    workspace: &Path,
    target: Option<&Path>,
    value: &OsStr,
    dispatcher: Option<Dispatcher>,
) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::env::split_paths(value).collect();
    if let Some(dispatcher) = dispatcher {
        if let Some(first) = paths
            .first()
            .filter(|first| {
                first.starts_with(dispatcher.target.join("hourly/prebuilt-artifacts"))
                    || (first.starts_with(&dispatcher.target)
                        && dispatcher.executable.as_deref().and_then(Path::parent)
                            == Some(first.as_path()))
            })
            .cloned()
        {
            // The dispatcher prepends its dependency directory and joins its inherited value.
            paths.retain(|path| *path != first);
            if paths == [PathBuf::new()] {
                paths.clear();
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let defaults = [
            PathBuf::from(home).join("lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/usr/lib"),
        ];
        if paths.ends_with(&defaults) {
            paths.truncate(paths.len() - defaults.len());
        }
    }
    let default_target = workspace.join("target");
    paths.retain(|path| {
        let absolute = workspace.join(path);
        !absolute.starts_with(&default_target)
            && !target.is_some_and(|target| absolute.starts_with(target))
    });
    paths
}

pub fn build_environment(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    declared_build_environment(name)
        || [
            "CARGO_PROFILE_",
            "CARGO_TARGET_",
            "CARGO_BUILD_",
            "CARGO_CFG_",
            "CARGO_FEATURE_",
            "RUSTC_",
            "RUSTFLAGS",
            "RUSTDOCFLAGS",
            "SOURCE_DATE_EPOCH",
            "CARGO_ENCODED_RUSTFLAGS",
            "SDKROOT",
            "DEVELOPER_DIR",
            "MACOSX_DEPLOYMENT_TARGET",
            "IPHONEOS_DEPLOYMENT_TARGET",
            "CC_",
            "CFLAGS",
            "AR_",
            "CXX_",
            "CXXFLAGS",
            "LDFLAGS",
            "DYLD_",
        ]
        .into_iter()
        .any(|prefix| name.starts_with(prefix))
            && !matches!(
                name,
                "CARGO_TARGET_DIR" | "CARGO_BUILD_JOBS" | "CARGO_BUILD_TARGET_DIR"
            )
        || matches!(name, "RUSTC" | "CC" | "AR" | "CXX" | "CARGO_INCREMENTAL")
}

fn library_paths(directory: &Path) -> io::Result<BTreeSet<PathBuf>> {
    directory
        .read_dir()
        .and_then(|entries| entries.map(|e| Ok(e?.path())).collect())
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("list Rust library directory {}: {e}", directory.display()),
            )
        })
}

pub(super) fn target_libraries(directory: &Path, snapshot: &mut Snapshot) -> io::Result<Hash> {
    let files = library_paths(directory)?;
    let mut hash = Sha256::new();
    for file in &files {
        snapshot.watch(file)?;
        let state = snapshot.files[file]
            .as_ref()
            .ok_or_else(|| io::Error::other(format!("{} disappeared", file.display())))?;
        frame(&mut hash, file.file_name().unwrap().as_encoded_bytes());
        hash.update(state.size.to_le_bytes());
        hash.update(state.modified.0.to_le_bytes());
        hash.update(state.modified.1.to_le_bytes());
    }
    snapshot
        .library_directories
        .insert(directory.to_owned(), files);
    Ok(hash.finalize().into())
}

#[cfg(test)]
#[path = "catalogue_metadata_tests.rs"]
mod metadata_tests;
