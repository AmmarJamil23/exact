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
    let mut recipes = Vec::new();
    let target = catalogue::target(simulator);
    let mut add = |catalogue: &str, packages: &[&str]| {
        let mut flags = Vec::new();
        catalogue_flags(&mut flags, catalogue, false);
        if catalogue.ends_with("-images") {
            flags.extend(["--cfg", "exact_vector_images"]);
        }
        for package in packages {
            let mut args = rust_archive_args(target, catalogue, &format!("exact-apple-{package}"));
            push_rustflags(&mut args, &flags);
            push_rustflags(&mut args, &["--cfg", "exact_literal_timers"]);
            recipes.push(args);
        }
    };
    let vectors = ["vectors", "image-reports", "images-shown"];
    for suffix in ["", "-typography", "-native", "-admission"] {
        let catalogue = format!("rust-vectors{suffix}");
        add(&catalogue, &vectors);
        add(&format!("{catalogue}-images"), &vectors);
    }
    let native = [
        "transport",
        "session",
        "images",
        "inputs",
        "image-reports",
        "shown",
        "images-shown",
    ];
    add("rust-native", &native);
    add("rust-admission", &native);
    add(
        "rust-typography",
        &[
            "session",
            "images",
            "image-reports",
            "shown",
            "images-shown",
        ],
    );
    add(
        "rust",
        &[
            "images",
            "inputs",
            "transport",
            "session",
            "image-reports",
            "shown",
            "images-shown",
        ],
    );
    recipes
}
