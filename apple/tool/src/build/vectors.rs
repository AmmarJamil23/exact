//! Vector data is baked before linking; only a reached SVG selects either archive.
use super::*;

pub(super) fn swift(
    out: &Path,
    sdk: &str,
    triple: &str,
    development: bool,
    cache: &Path,
    host: Option<&mut Vec<String>>,
) -> Result<PathBuf> {
    let archive = out.join("libExactVectors.a");
    let mut args = strings(&[
        "swiftc",
        "-parse-as-library",
        "-Osize",
        "-whole-module-optimization",
        "-swift-version",
        "5",
        "-module-name",
        "ExactVectors",
        "-sdk",
        sdk,
        "-target",
        triple,
        "-emit-library",
        "-static",
        "-emit-module",
        "-emit-module-path",
    ]);
    if let Some(host) = host {
        let dir = native_views::reuse::sdk_directory(out, "ExactVectors", host)?;
        args.push(dir.join("ExactVectors.swiftmodule").display().to_string());
        args.extend(native_views::reuse::cache_flags(cache)?);
    } else {
        args.push(out.join("ExactVectors.swiftmodule").display().to_string());
    }
    if development {
        args.extend(strings(&["-D", "VECTOR_SEEDS"]));
    } else {
        args.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
    }
    source_paths(&mut args, cache, sdk);
    super::paths::link_paths(&mut args);
    args.extend(["VectorRecord", "VectorView"].map(|n| {
        root()
            .join(format!("apple/vectors/swift/{n}.swift"))
            .display()
            .to_string()
    }));
    args.extend(["-o".into(), archive.display().to_string()]);
    run_swift(&args, cache)?;
    Ok(archive)
}
