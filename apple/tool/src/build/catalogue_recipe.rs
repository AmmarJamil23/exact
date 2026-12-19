pub(super) const RELEASE_CONFIG: &str = "toolchain/device/release.toml";
pub(super) const REMAP_WRAPPER: &str = "toolchain/device/remap-rustc";

/// LLVM function-merging and tail-merging flags for macOS release staticlibs.
pub(super) const MACOS_RELEASE_MERGE_FLAGS: [&str; 3] = [
    "-Cpasses=mergefunc",
    "-Cllvm-args=-mergefunc-use-aliases",
    "-Cllvm-args=-tail-merge-size=2",
];

/// AArch64 machine outliner flags applied during fat-LTO codegen of macOS release staticlibs.
/// Default AArch64 outlining skips non-`minsize` functions (including sysroot `core`/`alloc`/`std`
/// and `-O3` crates); `always` with two reruns outlines repeated instruction sequences across the
/// full linked archive while keeping the speed profile intact.
const MACOS_RELEASE_OUTLINER_FLAGS: [&str; 2] = [
    "-Cllvm-args=-enable-machine-outliner=always",
    "-Cllvm-args=-machine-outliner-reruns=2",
];

fn is_macos_release_staticlib(args: &[String]) -> bool {
    args.first().map(String::as_str) == Some("rustc")
        && flag(args, "--crate-type") == Some("staticlib")
        && flag(args, "--target").is_some_and(|target| target.ends_with("-apple-darwin"))
        && recipe_configs(args).any(|config| config == RELEASE_CONFIG)
        && recipe_configs(args).any(|config| {
            config.starts_with("build.rustflags=") && config.contains("-Cpasses=mergefunc")
        })
}

fn append_macos_release_outliner(args: &mut Vec<String>) {
    if !is_macos_release_staticlib(args)
        || recipe_configs(args).any(|config| {
            config.starts_with("build.rustflags=")
                && config.contains("-enable-machine-outliner=always")
        })
    {
        return;
    }
    let config = format!(
        "build.rustflags=['{}']",
        MACOS_RELEASE_OUTLINER_FLAGS.join("','")
    );
    let position = cargo_options_end(args);
    args.splice(position..position, strings(&["--config", &config]));
}

pub(super) fn names(simulator: bool) -> (&'static str, &'static str, &'static str) {
    if simulator {
        ("simulator", "iphonesimulator", "cache:apple-simulator")
    } else {
        ("device", "iphoneos", "cache:apple-device")
    }
}

pub(super) fn target(simulator: bool) -> &'static str {
    if simulator {
        "aarch64-apple-ios-sim"
    } else {
        "aarch64-apple-ios"
    }
}

pub(super) fn declared_build_environment(name: &str) -> bool {
    // The build-script output records for the catalogue's Cargo units.
    matches!(
        name,
        "EXACT_CORE_LINKS"
            | "EXACT_ORIGIN_CODE"
            | "ICU4X_DATA_DIR"
            | "LIBC_BUILD_VERBOSE"
            | "RUSTC_BOOTSTRAP"
            | "RUST_LIBC_UNSTABLE_FREEBSD_VERSION"
    )
}

/// What `input-check` reads, where Cargo's records of the host recipes put it.
#[derive(Debug, PartialEq)]
pub struct HostInputs {
    pub check: PathBuf,
    pub session: PathBuf,
    pub development: PathBuf,
}

pub(super) fn run_recipe_command(
    workspace: &Path,
    command: std::process::Command,
    program: &str,
    args: &[String],
) -> Result<String> {
    let output = run_recipe_output(workspace, command, program, args)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

fn run_recipe_output(
    workspace: &Path,
    mut command: std::process::Command,
    program: &str,
    args: &[String],
) -> Result<std::process::Output> {
    let output = command
        .current_dir(workspace)
        .args(args)
        .output()
        .map_err(|error| {
            Failure::environment(format!(
                "cannot start {program}: {error}; check the pinned toolchain"
            ))
        })?;
    if !output.status.success() {
        return Err(Failure::Internal(format!(
            "{program} {} refused ({}):\n{}\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output)
}
