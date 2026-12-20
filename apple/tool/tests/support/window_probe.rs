use exact_apple_stamp::plist::{render_info_plist, PlistOptions};
use exact_apple_tool::{
    root, run, run_swift_in,
    simulator::{simctl, simctl_output},
    strings,
};
use std::{fs, path::Path, time::Duration};

pub fn check(dir: &Path, sim: &str, os: &str, sources: &[&str], expected: &str) {
    let bundle = dir.join("Probe.app");
    fs::create_dir_all(&bundle).unwrap();
    let id = format!("org.exact.probe.test-{}", std::process::id());
    let plist = PlistOptions {
        minimum_os: os.into(),
        url_schemes: vec![],
        ..PlistOptions::minimal(&id, "Probe")
    };
    fs::write(bundle.join("Info.plist"), render_info_plist(&plist)).unwrap();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let mut compile = strings(&[
        "--sdk",
        "iphonesimulator",
        "swiftc",
        "-target",
        &format!("{arch}-apple-ios{os}-simulator"),
        "-module-name",
        &plist.module_name,
        "-o",
        bundle.join(&plist.executable_name).to_str().unwrap(),
        "tool/tests/support/WindowProbe.swift",
    ]);
    compile.extend(strings(sources));
    run_swift_in(&root().join("apple"), &compile, dir).unwrap();
    let app = bundle.to_str().unwrap();
    run("codesign", &strings(&["--force", "--sign", "-", app])).unwrap();
    simctl(&["install", sim, app]).unwrap();
    let launch = simctl_output(&["launch", "--console", sim, &id], Duration::from_secs(240));
    simctl(&["uninstall", sim, &id]).unwrap();
    let result = launch.unwrap();
    let log = String::from_utf8_lossy(&result.stdout);
    let errors = String::from_utf8_lossy(&result.stderr);
    println!("{log}");
    assert!(
        result.status.success() && log.lines().any(|line| line.trim() == expected),
        "expected {expected:?} on {sim}, got {}\n{log}\n{errors}",
        result.status
    );
}
