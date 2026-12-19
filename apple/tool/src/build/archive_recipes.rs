#[cfg(any(unix, test))]
fn rust_archive_args(target: &str, catalogue: &str, package: &str) -> Vec<String> {
    rust_archive_in(target, &format!("target/skelios/{catalogue}"), package)
}

// Both flavors use Cargo's release profile. Only development hosts select this fact.
const IOS_DEVELOPMENT: &str = "exact_ios_development";

fn rust_archive_in(target: &str, directory: &str, package: &str) -> Vec<String> {
    strings(&[
        "rustc",
        "--locked",
        "-p",
        package,
        "--release",
        "--lib",
        "--target",
        target,
        "--crate-type",
        "staticlib",
        "--target-dir",
        directory,
        "--config",
        catalogue::RELEASE_CONFIG,
    ])
}

fn catalogue_flags(flags: &mut Vec<&str>, catalogue: &str, images: bool) {
    let base_catalogue = catalogue.strip_suffix("-images").unwrap_or(catalogue);
    let is_vectors = base_catalogue.starts_with("rust-vectors");
    if is_vectors {
        flags.extend(["--cfg", "exact_vectors"]);
    }
    match base_catalogue {
        "rust-admission" | "rust-vectors-admission" => flags.extend([
            "--cfg",
            "exact_typography",
            "--cfg",
            "exact_native",
            "--cfg",
            "exact_scene_admission",
        ]),
        "rust-native" | "rust-vectors-native" => {
            flags.extend(["--cfg", "exact_typography", "--cfg", "exact_native"])
        }
        "rust-typography" | "rust-vectors-typography" => {
            flags.extend(["--cfg", "exact_typography"])
        }
        _ if images => flags.extend(["--cfg", "exact_typography"]),
        _ => {}
    }
    if images {
        flags.extend(["--cfg", "exact_canvas_images"]);
        if is_vectors {
            flags.extend(["--cfg", "exact_vector_images"]);
        }
    }
}

// Both flavors use Cargo's release profile. Only shipping archives trade
// extra code generation time for a smaller executable (LLP 1258.002 D3).
fn macos_release_flags(target: &str, development: bool) -> Vec<&'static str> {
    if development || !target.ends_with("-apple-darwin") {
        return Vec::new();
    }
    let mut flags = vec![
        "-Cpasses=mergefunc",
        "-Cllvm-args=-mergefunc-use-aliases",
        "-Cllvm-args=-tail-merge-size=2",
    ];
    if target == "aarch64-apple-darwin" {
        // Outline size-profile crates and prebuilt stdlib; toolchain/device/remap-rustc marks
        // speed-profile layout solvers and SIMD UTF-8 validation `nooutline`.
        flags.extend([
            "-Cllvm-args=-enable-machine-outliner=always",
            "-Cllvm-args=-machine-outliner-reruns=2",
        ]);
    }
    flags
}

fn push_rustflags(args: &mut Vec<String>, flags: &[&str]) {
    if !flags.is_empty() {
        args.push("--config".into());
        args.push(format!("build.rustflags=['{}']", flags.join("','")));
    }
}

#[cfg(test)]
#[test]
fn both_sdk_catalogues_declare_fifty_archives() {
    assert_eq!(archive_recipes(true).len(), 50, "simulator");
    assert_eq!(archive_recipes(false).len(), 50, "device");
}

#[cfg(any(unix, test))]
fn archive_recipes(simulator: bool) -> Vec<Vec<String>> {
    let mut recipes = vectors::archive_recipes(simulator);
    let target = catalogue::target(simulator);
    let mut args = rust_archive_args(target, "rust", "exact-apple-session");
    let mut typography_args = args.clone();
    let directory = typography_args
        .iter_mut()
        .find(|arg| arg.as_str() == "target/skelios/rust")
        .unwrap();
    *directory = "target/skelios/rust-typography".into();
    typography_args.extend(strings(&[
        "--config",
        "build.rustflags=['--cfg','exact_typography']",
    ]));
    let mut native_args = typography_args.clone();
    *native_args
        .iter_mut()
        .find(|a| a.as_str() == "target/skelios/rust-typography")
        .unwrap() = "target/skelios/rust-native".into();
    *native_args.last_mut().unwrap() =
        "build.rustflags=['--cfg','exact_typography','--cfg','exact_native']".into();
    let mut admission_args = native_args.clone();
    *admission_args
        .iter_mut()
        .find(|a| a.as_str() == "target/skelios/rust-native")
        .unwrap() = "target/skelios/rust-admission".into();
    *admission_args.last_mut().unwrap() =
        "build.rustflags=['--cfg','exact_typography','--cfg','exact_native','--cfg','exact_scene_admission']".into();
    for mut args in [native_args, admission_args] {
        for package in [
            "transport",
            "session",
            "images",
            "inputs",
            "image-reports",
            "shown",
            "images-shown",
        ] {
            args[3] = format!("exact-apple-{package}");
            recipes.push(args.clone());
        }
    }
    for package in [
        "session",
        "images",
        "image-reports",
        "shown",
        "images-shown",
    ] {
        typography_args[3] = format!("exact-apple-{package}");
        recipes.push(typography_args.clone());
    }
    for package in [
        "images",
        "inputs",
        "transport",
        "session",
        "image-reports",
        "shown",
        "images-shown",
    ] {
        args[3] = format!("exact-apple-{package}");
        recipes.push(args.clone());
    }
    recipes
}
