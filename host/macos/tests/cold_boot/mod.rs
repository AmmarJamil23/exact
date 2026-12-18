use super::{build_window_fixture, workspace_root, WindowMode};
use std::{fs, process::Command};

#[test]
fn appkit_cold_boot_launch_order_and_initial_appearance() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let contents = root.join("ColdBoot.app/Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos).unwrap();
    fs::create_dir_all(&resources).unwrap();
    fs::write(
        contents.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>org.example.coldboot</string>
  <key>CFBundleName</key><string>ColdBoot</string>
  <key>CFBundleExecutable</key><string>ColdBoot</string>
</dict></plist>"#,
    )
    .unwrap();
    let plan = resources.join("plan.bin");
    fs::write(&plan, b"plan").unwrap();
    let host = workspace_root().join("host/macos/swift");
    let harness = root.join("ColdBootHarness.swift");
    fs::write(
        &harness,
        format!(
            "{}\n{}",
            include_str!("ColdBootStartup.swift"),
            include_str!("../../swift/Launch.swift")
        ),
    )
    .unwrap();
    let executable = macos.join("ColdBoot");
    let compiled = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
        ])
        .arg(host.join("App.swift"))
        .arg(host.join("Viewport.swift"))
        .arg(host.join("WindowInsets.swift"))
        .arg(host.join("SystemScheme.swift"))
        .arg(&harness)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "compile ColdBoot harness:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let run = |extra: &[&str], name: &str| {
        let log = root.join(format!("{name}.log"));
        let _ = fs::remove_file(&log);
        let out = Command::new(&executable)
            .args(["--exact-background", "--boot-log"])
            .arg(&log)
            .args(extra)
            .output()
            .unwrap();
        let events = fs::read_to_string(&log).unwrap_or_default();
        (out, events)
    };
    for (name, extra) in [
        ("default", &[][..]),
        (
            "dark",
            &["--exact-appearance", "dark", "--verify-toggle"][..],
        ),
        (
            "light",
            &["--exact-appearance", "light", "--verify-toggle"][..],
        ),
    ] {
        let (out, events) = run(extra, name);
        assert!(
            out.status.success(),
            "{name} failed:\n{}\n{events}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            events, "launch1.start\nlaunch2.start\nplan.load\nlaunch2.stop\nlaunch1.stop\n",
            "{name}"
        );
    }
    let (refused, refused_events) = run(&["--fail-launch2"], "refused");
    assert!(!refused.status.success());
    assert_eq!(
        refused_events,
        "launch1.start\nlaunch2.start\nlaunch1.stop\ndelivery.refused\n"
    );
    fs::remove_file(&plan).unwrap();
    let (missing, missing_events) = run(&[], "missing-plan");
    let missing_err = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing_err.contains("missing Resources/plan.bin"),
        "{missing_err}"
    );
    assert_eq!(
        missing_events,
        "launch1.start\nlaunch2.start\nlaunch2.stop\nlaunch1.stop\n"
    );
}

#[test]
#[ignore = "builds direct and worker AppKit bundles and verifies commit-0 dark/light parity"]
fn appkit_commit0_appearance_parity_direct_and_worker() {
    for worker in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        let list = if worker {
            "\n      list virtualized=true width=240 height=120 estimated-item-height=30:\n        for i in range(60) key=`r${i}`:\n          row height=30:\n            text `Row ${i}`"
        } else {
            ""
        };
        fs::write(
            app.join("app.contract"),
            format!(
                r#"type Viewport = {{ prefersColorScheme: string }}
component App:
  resource vp = exactViewport() as shape Viewport
  view:
    column width="100%" height="100%" background-color="light-dark(#f8fafc, #0f172a)" testId="root":
      text vp.prefersColorScheme color="light-dark(#111827, #f9fafb)" testId="scheme"{list}
"#
            ),
        )
        .unwrap();
        fs::write(
            app.join("app.json"),
            format!(
                r#"{{"app":{{"id":"org.example.commit0","name":"Commit0"}},"host":{{"macos":{{"workerEngine":{worker}}}}}}}"#
            ),
        )
        .unwrap();
        let out = dir.path().join("out");
        let home = build_window_fixture(
            app,
            &out,
            "Commit0",
            include_str!("Commit0Appearance.swift"),
            WindowMode::Offscreen,
        );
        let root = home.path().canonicalize().unwrap();
        let executable = root.join("Commit0.app/Contents/MacOS/Commit0");
        for args in [
            &["--exact-background"][..],
            &["--exact-background", "--exact-appearance", "dark"][..],
            &["--exact-background", "--exact-appearance", "light"][..],
        ] {
            let result = Command::new(&executable)
                .args(args)
                .current_dir(&root)
                .env("HOME", &root)
                .env("CFFIXED_USER_HOME", &root)
                .env("TMPDIR", &root)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "worker={worker} args={args:?} failed:\n{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
}
