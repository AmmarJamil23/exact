//! Native reference packaging needs the Android SDK and JDK on Windows (LLP 1209.002 D1).
#![cfg(windows)]

use std::{env, fs, path::PathBuf, process::Command};

#[test]
#[ignore = "requires ANDROID_HOME, JAVA_HOME and Android build tools"]
fn signed_reference_without_shell_or_rust_on_path() {
    let scratch = tempfile::tempdir().unwrap();
    let output = scratch.path().join("APK output");
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap());
    let mut build = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"));
    build
        .current_dir(scratch.path())
        .env("PATH", system.join("System32"))
        .env("RUSTUP_HOME", scratch.path().join("no-rust"))
        .args(["build", "reference"])
        .arg(&output);
    let result = build.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let apk = output.join("reference.apk");
    let signed = fs::read(&apk).unwrap();
    assert!(signed.starts_with(b"PK"));
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
    let failed = build
        .env("JAVA_HOME", scratch.path().join("missing"))
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("JAVA_HOME"));
    assert_eq!(fs::read(apk).unwrap(), signed);
}
