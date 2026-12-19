use super::compiler_work_dir;
use std::{fs, os::unix::fs::symlink};

#[test]
fn seeded_output_alias_keeps_one_compiler_path() {
    let temp = tempfile::tempdir().unwrap();
    let real = temp.path().join("original");
    fs::create_dir(&real).unwrap();
    let alias = temp.path().join("alias");
    symlink(&real, &alias).unwrap();

    let first = compiler_work_dir(&real.join("out")).unwrap();
    let links = first.join("core-links.rs");
    fs::write(&links, "existing links").unwrap();
    let next = compiler_work_dir(&alias.join("out")).unwrap();
    assert_eq!(next, first, "Swift module paths must match byte for byte");
    assert_eq!(fs::read_to_string(links).unwrap(), "existing links");

    let other = compiler_work_dir(&alias.join("another")).unwrap();
    assert_ne!(other, first);
    assert!(compiler_work_dir(&first.join("core-links.rs")).is_err());
}

#[test]
#[cfg(target_os = "linux")]
fn seeded_non_utf8_work_path_reports_the_fix() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let temp = tempfile::tempdir().unwrap();
    let hidden = temp.path().join(OsStr::from_bytes(b"out-\xff"));
    fs::create_dir(&hidden).unwrap();
    let alias = temp.path().join("alias");
    symlink(&hidden, &alias).unwrap();
    assert!(compiler_work_dir(&alias).unwrap_err().contains("UTF-8"));
}

#[test]
fn seeded_shared_development_host_links_no_playback_controls() {
    let shared = crate::select::dynamic_dev_selection(crate::DEFAULT_MIN_OS);
    assert!(shared.video && !shared.video_controls);
    assert!(!shared.capabilities().contains("video_controls"));
    let work = std::path::Path::new("/work");
    let shared_sources = super::host_sources(&shared, work, false);
    assert!(shared_sources
        .iter()
        .any(|p| p.ends_with("VideoView.swift")));
    assert!(!shared_sources
        .iter()
        .any(|p| p.ends_with("VideoControls.swift")));
    let shared_frameworks = super::frameworks(&shared);
    assert!(shared_frameworks.iter().any(|f| f == "AVFoundation"));
    assert!(!shared_frameworks.iter().any(|f| f == "AVKit"));
    let (_, links) = super::emit_links(&shared);
    assert!(
        links.contains("func presentMacVideoControls(_ view: SceneVideoView, _ shown: Bool) {}")
    );
    assert!(!links.contains("presentPlaybackControls"));
}

#[test]
fn video_controls_require_a_dedicated_development_host() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let config = super::MacosAppConfig::defaults_for("Clips");
    for (props, dedicated) in [
        ("", false),
        ("controls=false", false),
        ("controls=true", true),
        ("controls=shown", true),
    ] {
        fs::write(
            dir.join("app.contract"),
            format!(
                "component App:\n  state shown = false\n  view:\n    video src=\"https://media.example/clip.mp4\" {props} width=320 height=180\n"
            ),
        )
        .unwrap();
        let compiled = super::compile_presented_app(dir, None).unwrap();
        for release in [false, true] {
            let selected = super::select_for_plan(&compiled.plan, &config, release);
            let sources = super::host_sources(&selected, dir, false);
            let frameworks = super::frameworks(&selected);
            assert_eq!(
                sources
                    .iter()
                    .filter(|p| p.ends_with("VideoControls.swift"))
                    .count(),
                usize::from(dedicated),
                "{props}"
            );
            assert_eq!(
                frameworks.iter().filter(|f| *f == "AVKit").count(),
                usize::from(dedicated),
                "{props}"
            );
        }
        let (compatible, report) =
            super::compatibility::requirements(&compiled, &config, dir, false);
        assert_eq!(compatible, !dedicated, "{props}: {report}");
        let expected = if dedicated {
            serde_json::json!(["video_controls"])
        } else {
            serde_json::json!([])
        };
        assert_eq!(report["missing"], expected, "{props}: {report}");
    }
}

#[test]
fn origin_build_reports_audio_and_only_the_videos_that_request_controls() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("app.contract"),
        r#"type Clip = { id: string, sort: number }
collection clips: Clip key id origin:
  order (sort desc)

component App:
  state shown = false
  view:
    column:
      audio "assets/song.mp3" controls=true
      video "assets/clip.mp4" controls=false
      video "assets/clip.mp4" controls=shown
      video "assets/clip.mp4" controls=true
      list virtualized=true height=160 estimated-item-height=40:
        for c in clips:
          row height=40:
            text c.id
"#,
    )
    .unwrap();
    let Err(super::BuildError::Presentation(failure)) =
        super::compile_presented_app(dir.path(), None)
    else {
        panic!("the Origin build must refuse unsupported media before packaging");
    };
    let sites = |key| {
        failure
            .refusals
            .iter()
            .find(|r| r.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key} in {failure:?}"))
            .sites
            .len()
    };
    assert_eq!(sites("node.Audio"), 1);
    assert_eq!(sites("host.macos.video-controls"), 2);
}

#[test]
fn seeded_mac_swift_job_requires_all_cache_options() {
    let work = std::path::Path::new("/work/one");
    let flags = [
        "-explicit-module-build",
        "-cache-compile-job",
        "-cas-path",
        "-pch-output-dir",
    ];
    for release in [false, true] {
        let job = |help: &str| super::swift_job_flags(work, release, help);
        let args = job(&flags.join(" "));
        assert!(
            flags.iter().all(|f| args.iter().any(|a| a == f)),
            "{args:?}"
        );
        assert!(args.iter().any(|a| a == "-whole-module-optimization"));
        for flag in ["-Osize", "-g", "-emit-object"] {
            assert_eq!(args.iter().any(|a| a == flag), release);
        }
        assert_eq!(args.iter().any(|a| a == "DEVELOPMENT"), !release);
        for flag in flags {
            let partial = flags.join(" ").replace(flag, &format!("{flag}-other"));
            let uncached = job(&partial);
            assert_eq!(uncached, job(""));
            assert!(flags.iter().all(|f| !uncached.iter().any(|a| a == f)));
        }
    }
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "compiles a Mac host across staged paths and changed generated bindings"]
fn swift_reuses_unchanged_inputs_and_reads_changed_bindings() {
    use std::process::Command;
    let help = super::sdk_tool(
        "xcrun",
        &super::strings(&["--sdk", "macosx", "swiftc", "-help-hidden"]),
    )
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let work = compiler_work_dir(tmp.path()).unwrap();
    let flags = super::swift_job_flags(&work, false, &help);
    let traced = flags.iter().any(|arg| arg == "-cache-compile-job")
        && help
            .split_whitespace()
            .any(|arg| arg == "-Rcache-compile-job");
    fs::write(work.join("Bridge.h"), "#include \"Links.h\"\n").unwrap();
    fs::write(
        work.join("App.swift"),
        "@main struct App { static func main() { print(bound() + label) } }",
    )
    .unwrap();
    for (stage, (bound, label, hit)) in [
        (10, 2, false),
        (10, 2, true),
        (11, 2, false),
        (11, 3, false),
        (11, 3, true),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(
            work.join("Links.h"),
            format!("static inline int bound(void) {{ return {bound}; }}\n"),
        )
        .unwrap();
        fs::write(
            work.join("Links.swift"),
            format!("let label: Int32 = {label}\n"),
        )
        .unwrap();
        let generation = tmp.path().join(stage.to_string());
        fs::create_dir(&generation).unwrap();
        let exe = generation.join("Test");
        let result = Command::new("xcrun")
            .current_dir(&work)
            .args([
                "--sdk",
                "macosx",
                "swiftc",
                "-parse-as-library",
                "-import-objc-header",
            ])
            .arg(work.join("Bridge.h"))
            .args(&flags)
            .args(traced.then_some("-Rcache-compile-job"))
            .arg("-module-cache-path")
            .arg(exact_apple_tool::swift_module_cache(&work))
            .args(["App.swift", "Links.swift", "-o"])
            .arg(&exe)
            .output()
            .unwrap();
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{diagnostic}");
        if traced {
            assert_eq!(
                diagnostic.contains("cache hit for input file"),
                hit,
                "{diagnostic}"
            );
        }
        let run = Command::new(exe).output().unwrap();
        assert!(run.status.success());
        assert_eq!(run.stdout, format!("{}\n", bound + label).as_bytes());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn bundle_plan_round_trip() {
    #[link(name = "compression")]
    unsafe extern "C" {
        fn compression_decode_buffer(
            dst: *mut u8,
            capacity: usize,
            src: *const u8,
            size: usize,
            scratch: *mut std::ffi::c_void,
            algorithm: u32,
        ) -> usize;
    }
    let (raw, frame) = compiled_plan();
    assert!(frame.len() < raw.len());
    assert_eq!(&frame[..8], b"EXACTZ1\0");
    assert_eq!(&frame[8..16], &(raw.len() as u64).to_le_bytes());
    let payload = &frame[16..];
    let mut decoded = vec![0; raw.len() + 1];
    // SAFETY: Both buffers are live, disjoint and sized as passed.
    let n = unsafe {
        compression_decode_buffer(
            decoded.as_mut_ptr(),
            decoded.len(),
            payload.as_ptr(),
            payload.len(),
            std::ptr::null_mut(),
            0x801,
        )
    };
    assert_eq!(&decoded[..n], raw);
}

#[cfg(target_os = "macos")]
fn compiled_plan() -> (Vec<u8>, Vec<u8>) {
    use sha2::{Digest, Sha256};
    let text = "repeated text ".repeat(1024);
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.contract"),
        format!("component App:\n  view:\n    text \"{text}\"\n"),
    )
    .unwrap();
    let compiled = super::compile_presented_app(app.path(), None).unwrap();
    let raw = compiled.plan.encode();
    assert!(raw.starts_with(b"EXPL"));
    assert_eq!(compiled.plan_digest, format!("{:x}", Sha256::digest(&raw)));
    let config = super::MacosAppConfig::defaults_for("reader");
    let dedicated = super::select_for_plan(&compiled.plan, &config, true);
    for host in [dedicated, dynamic_dev_selection(&config.minimum_os)] {
        let (_, links) = super::emit_links(&host);
        assert_eq!(
            links
                .matches(exact_apple_tool::build::delivery::MACOS_PLAN_READER)
                .count(),
            1
        );
    }
    (raw, compiled.plan_bytes)
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_swift_bundle_plan_decoder() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("decoder");
    let (raw, frame) = compiled_plan();
    fs::write(dir.path().join("plain"), &raw).unwrap();
    fs::write(dir.path().join("plan.bin"), frame).unwrap();
    assert!(Command::new("xcrun")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "swiftc",
            "../../apple/delivery/swift/BundlePlan.swift",
            "tests/BundlePlanTests.swift",
            "-o"
        ])
        .arg(&bin)
        .status()
        .unwrap()
        .success());
    assert!(Command::new(bin)
        .current_dir(dir.path())
        .status()
        .unwrap()
        .success());
    let cached: Vec<_> = fs::read_dir(dir.path().join("plan-cache"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(cached.len(), 1);
    let cached_bytes: &'static [u8] = fs::read(&cached[0]).unwrap().leak();
    assert_eq!(cached_bytes, raw.as_slice());
    let mapped = exact_plan::input::PlanInput::decode_mapped::<{ exact_plan::table_id::ALL_MASK }>(
        cached_bytes,
    )
    .unwrap();
    let decoded = mapped.plan();
    let range = cached_bytes.as_ptr_range();
    assert!(decoded.strings.is_lent());
    assert!(decoded.strings.iter().all(|s| range.contains(&s.as_ptr())));
    let code = decoded.code_bytes();
    assert_eq!(decoded.code_owned_bytes(), 0);
    assert!(matches!(code, std::borrow::Cow::Borrowed(_)));
    if !code.is_empty() {
        assert!(range.contains(&code.as_ptr()));
    }
    if !decoded.data.is_empty() {
        assert!(range.contains(&decoded.data.as_ptr()));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_keeps_the_raw_plan_when_framing_would_grow_it() {
    let tiny: Vec<u8> = (0..32).collect();
    assert_eq!(super::delivery::bundle_plan(tiny.clone()), tiny);
}

#[test]
fn source_apps_share_the_dynamic_template_only_when_writable() {
    let temp = tempfile::tempdir().unwrap();
    let ws = temp.path();
    let template = |path: &str| {
        super::publish::template_workspace(ws, &ws.join(path))
            .unwrap()
            .0
    };
    let shared = template("target/dev-macos/apps/hello/host");
    assert_eq!(shared, template("target/dev-macos/apps/group/alerts/host"));
    let local = "external/.exact/dev-macos";
    assert_eq!(template(local), ws.join(local));
    fs::create_dir_all(ws.join("loop/tables")).unwrap();
    fs::write(ws.join("loop/tables/units.toml"), "").unwrap();
    assert_eq!(template(local), shared);
    let sibling = "linked/target/dev-macos/apps/group/alerts/host";
    assert_eq!(template(sibling), ws.join(sibling));
    for marker in ["loop/tables/units.toml", "cli/tables/operations.toml"] {
        let file = ws.join("linked").join(marker);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
    assert_eq!(template(sibling), shared);
    for path in [
        "target/dev-macos/apps-copy",
        "external/custom",
        "linked/target/dev-macos/apps/group/custom",
    ] {
        assert_eq!(template(path), ws.join(path));
    }
    fs::remove_dir_all(&shared).unwrap();
    fs::write(&shared, "occupied").unwrap();
    assert_eq!(template(local), ws.join(local));
    assert_eq!(fs::read_to_string(shared).unwrap(), "occupied");
}

#[test]
fn compiled_plan_and_app_bindings_decide_reuse() {
    use super::{compatibility::requirements, compile_presented_app, MacosAppConfig};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("app.contract"),
        "component App:\n  view:\n    text \"Hello\"\n",
    )
    .unwrap();
    let mut app = compile_presented_app(dir, None).unwrap();
    let mut config = MacosAppConfig::defaults_for("hello");
    let (compatible, report) = requirements(&app, &config, dir, false);
    assert!(compatible, "{report}");
    assert!(requirements(&app, &config, dir, true).1["missing"] == serde_json::json!(["worlds"]));
    for file in ["app.ts", "delivery.json"] {
        fs::write(dir.join(file), "").unwrap();
        assert!(!requirements(&app, &config, dir, false).0);
        fs::remove_file(dir.join(file)).unwrap();
    }
    config.store = true;
    config.launch.push("Launch.swift".into());
    config.workspace = Some(
        serde_json::from_value(serde_json::json!({
            "panes": ["a","b"], "dividers": ["d"], "rows": "r",
            "documentField": "f", "documentTitle": "t"
        }))
        .unwrap(),
    );
    app.origin_envelope = Some(vec![]);
    assert_eq!(
        requirements(&app, &config, dir, false).1["missing"],
        serde_json::json!(["launch", "origin", "store", "workspace_bindings"])
    );
}

#[test]
fn wakelock_requires_a_standalone_window_in_check_and_build() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let source = "component App:\n  view:\n    column wakelock=\"screen\":\n      text \"Play\"\n";
    fs::write(app.join("app.contract"), source).unwrap();
    let compiled = super::compile_presented_app(app, None).unwrap();
    let plan = &compiled.plan;
    crate::admit_plan(plan, app, false).unwrap();
    let config = super::MacosAppConfig::defaults_for("Wake");
    let (compatible, report) = super::compatibility::requirements(&compiled, &config, app, false);
    assert!(!compatible, "{report}");
    assert_eq!(report["missing"], serde_json::json!(["core.wakelock"]));

    let origin = crate::admit_plan(plan, app, true).unwrap_err();
    assert_eq!(origin[0].key.as_deref(), Some("prop.wakelock"));

    fs::write(app.join("app.json"), r#"{"app":{"id":"dev.exact.wake","name":"Wake"},"worlds":{"world":"exact-game-vector-swarm"}}"#).unwrap();
    let check = crate::admit_plan(plan, app, false).unwrap_err();
    let Err(super::BuildError::Presentation(build)) = super::compile_presented_app(app, None)
    else {
        panic!("a world has no wake reader");
    };
    assert_eq!(check, build.refusals);
    assert_eq!(check, origin);
}

#[test]
fn only_an_intact_template_with_the_same_native_inputs_is_reusable() {
    use super::compatibility::{mismatch, seal};
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let exe = dir.join("host");
    fs::write(&exe, b"host").unwrap();
    let key = json!({"target":"mac", "minimum_os":"14", "plan_format":"a", "provided":["field"],
        "sdk":"1", "swift":"2", "clang":"3", "builder":"b", "inputs":"c", "archive":"d"});
    assert!(mismatch(dir, &exe, &key).is_some());
    seal(dir, &exe, &key).unwrap();
    assert_eq!(mismatch(dir, &exe, &key), None);
    for field in key.as_object().unwrap().keys() {
        let mut changed = key.clone();
        changed[field] = json!("changed");
        assert_eq!(mismatch(dir, &exe, &changed), Some(field.as_str()));
    }
    fs::write(&exe, b"edit").unwrap();
    assert!(mismatch(dir, &exe, &key).is_some());
    fs::write(dir.join(".host-key"), b"legacy").unwrap();
    assert!(mismatch(dir, &exe, &key).is_some());
}

use crate::select::dynamic_dev_selection;

#[test]
fn page_zoom_template_provides_the_command_and_popover_transform() {
    let mut host = dynamic_dev_selection("14.0");
    for enabled in [true, false] {
        assert_eq!(host.capabilities().contains("page_zoom"), enabled);
        let (_, swift) = super::emit_links(&host);
        assert_eq!(
            swift.contains(include_str!("../swift/PageZoom.swift")),
            enabled
        );
        assert_eq!(
            swift.contains(include_str!("../swift/PagePopovers.swift")),
            enabled
        );
        host.page_zoom = false;
    }
}

#[test]
fn missing_native_features_prevent_reuse() {
    let host = dynamic_dev_selection("14.0");
    assert!(host.capabilities().contains("core.bound_path"));
    assert!(host.capabilities().contains("vector_metrics"));
    let mut app = host.clone();
    app.dialog_commands = false;
    assert!(app.capabilities().is_subset(&host.capabilities()));
    app.prepare_editor = true;
    app.archive_plan.clipboard_writer = true;
    let missing = app
        .capabilities()
        .difference(&host.capabilities())
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(missing, ["core.clipboard_writer", "prepare_editor"]);
}

#[test]
fn native_snapshot_tracks_rust_and_manifest_changes_even_at_restored_mtime() {
    use super::compatibility::{archive_path, prepare_archive, rust_inputs};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let file = root.join("lib.rs");
    let archive = archive_path(root);
    fs::create_dir_all(archive.parent().unwrap()).unwrap();
    let deps = archive.with_extension("d");
    use sha2::Digest;
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    let read = || rust_inputs(&deps, root, later).map(|h| h.finalize());
    assert!(read().is_none());
    fs::write(&file, "one").unwrap();
    fs::write(&deps, format!("host.a: {}\n", file.display())).unwrap();
    let stamp = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    fs::File::open(&file).unwrap().set_modified(stamp).unwrap();
    assert!(rust_inputs(&deps, root, std::time::UNIX_EPOCH).is_none());
    let first = read().unwrap();
    fs::write(root.join("Cargo.toml"), "changed").unwrap();
    let second = read().unwrap();
    assert_ne!(first, second);
    fs::write(&archive, b"old").unwrap();
    prepare_archive(root, root).unwrap();
    assert!(archive.exists());
    let replacement = root.join("replacement");
    fs::write(&replacement, "two").unwrap();
    fs::File::open(&replacement)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    fs::rename(&replacement, &file).unwrap();
    assert_ne!(read().unwrap(), second);
    // Keep the changed input strictly newer than the archive even on coarse clocks.
    fs::File::open(&archive)
        .unwrap()
        .set_modified(stamp + std::time::Duration::from_secs(1))
        .unwrap();
    prepare_archive(root, root).unwrap();
    assert!(!archive.exists(), "Cargo can reuse an older replacement");
    fs::create_dir_all(archive.parent().unwrap()).unwrap();
    fs::write(&deps, format!("host.a: {}\n", file.display())).unwrap();
    fs::remove_file(file).unwrap();
    assert!(read().is_none());
    fs::write(&deps, "broken").unwrap();
    assert!(read().is_none());
}

#[test]
fn a_provider_free_app_can_share_compilers_without_a_reusable_host() {
    let packages = super::local::Packages::default();
    assert!(packages.shares_compiler_work());
    assert!(!packages.can_reuse_host());
}
