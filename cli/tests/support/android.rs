//! The installed APK builder needs the SDK tools without a Rust installation.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub fn executable(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "#!/bin/sh\n: > \"$JAVA_HOME/invoked\"\nexit 82\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Return one tool from each package and the remedy for its absence.
pub fn install(root: &Path, sdk: &Path) -> [(PathBuf, &'static str); 3] {
    let host = if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    };
    let tools = sdk.join("build-tools/37.0.0");
    let ndk = sdk.join(format!(
        "ndk/27.1.12297006/toolchains/llvm/prebuilt/{host}/bin"
    ));
    let jdk = root.join("jdk");
    for name in ["aapt2", "d8", "zipalign", "apksigner"] {
        executable(&tools.join(name));
    }
    let clang = ndk.join("aarch64-linux-android31-clang");
    executable(&clang);
    for name in ["llvm-ar", "llvm-strip", "llvm-nm"] {
        executable(&ndk.join(name));
    }
    for name in ["java", "javac", "keytool"] {
        executable(&jdk.join("bin").join(name));
    }
    fs::write(jdk.join("release"), "JAVA_VERSION=\"17.0.1\"\n").unwrap();
    executable(&root.join("bin/zip"));
    [
        (tools.join("aapt2"), "sdkmanager 'build-tools;37.0.0'"),
        (clang, "sdkmanager 'ndk;27.1.12297006'"),
        (jdk.join("bin/javac"), "JAVA_HOME"),
    ]
}

pub fn configure(command: &mut std::process::Command, root: &Path) {
    command
        .env("JAVA_HOME", root.join("jdk"))
        .env("RUSTUP_HOME", root.join("rustup"))
        .env("PATH", root.join("bin"));
}
