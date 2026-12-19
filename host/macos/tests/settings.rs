//! A minimal settings display still needs the preferences store before its first frame.
use exact_macos::{
    build::{collect_cdecl_symbols, preview_recipe_args, release_link_flags, release_swift_flags},
    MacosAppConfig,
};
use std::collections::BTreeSet;

#[test]
fn standalone_appkit_links_root_settings_only_for_persisted_slots() {
    let config = MacosAppConfig::defaults_for("units");
    for (marker, expected) in [(" persist", true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App\n  state units = \"cm\"{marker}\n  view\n    text units\n"
        ))
        .unwrap();
        for release in [true, false] {
            let (selection, args) = preview_recipe_args(&plan, &config, release).unwrap();
            assert_eq!(
                args.iter().any(|a| a.contains("exact_root_settings")),
                expected
            );
            assert_eq!(selection.no_std, release && !expected);
            let (_, swift) = exact_macos::links::emit_links(&selection);
            assert_eq!(swift.contains("--exact-settings-dir"), expected);
        }
    }
}

#[test]
fn macos_release_swift_and_linker_flags_trim_metadata_and_preserve_dsym_and_tls() {
    let swift = release_swift_flags();
    for required in [
        "-Osize",
        "-g",
        "-emit-object",
        "-disable-reflection-metadata",
        "-internalize-at-link",
        "-conditional-runtime-records",
        "-mergeable-traps",
    ] {
        assert!(swift.contains(&required), "missing {required}: {swift:?}");
    }
    assert!(
        !swift.contains(&"-mergeable-symbols"),
        "deprecated -mergeable-symbols must stay absent"
    );

    let empty = BTreeSet::new();
    let signed = release_link_flags(false, &empty);
    let unsigned = release_link_flags(true, &empty);
    for required in [
        "-no-stdlib-rpath",
        "-dead_strip_dylibs",
        "-no_exported_symbols",
        "-objc_stubs_small",
        "-no_function_starts",
    ] {
        assert!(signed.iter().any(|a| a == required), "signed: {signed:?}");
        assert!(
            unsigned.iter().any(|a| a == required),
            "unsigned: {unsigned:?}"
        );
    }
    assert!(!signed.iter().any(|a| a == "-exported_symbol"));
    assert!(!unsigned.iter().any(|a| a == "-exported_symbol"));
    assert!(signed.iter().any(|a| a == "-no_adhoc_codesign"));
    assert!(!unsigned.iter().any(|a| a == "-no_adhoc_codesign"));
    for forbidden in ["-S", "-merge_zero_fill_sections"] {
        assert!(
            !signed.iter().any(|a| a == forbidden),
            "release link flags must not pass {forbidden} before dsymutil/TLS setup"
        );
    }
}

#[test]
fn macos_collect_cdecl_symbols_scans_app_swift_sources_and_skips_comments_and_strings() {
    let swift = r##"
// @_cdecl("ignored_line_comment")
/* outer /* nested */ @_cdecl("ignored_block_comment") */
let regular = "@_cdecl(\"ignored_string\")"
let raw = #"@_cdecl("ignored_raw_string")"#
let multiline = """
@_cdecl("ignored_multiline_string")
"""
@_cdecl_other("ignored_prefix")
@_cdecl("")
@_cdecl("1leading_digit")
@_cdecl("bad-dash")
@_cdecl("bad space")
@_cdecl("app_hook_example")
public func appHookExample() -> Int32 { 1 }
@_cdecl ( "app_hook_spaced" )
public func appHookSpaced() -> Int32 { 2 }
@_cdecl(
    "_leading_underscore_3"
)
public func leadingUnderscore() -> Int32 { 3 }
@_cdecl("app_hook_example")
public func dupName() {}
"##;
    let symbols = collect_cdecl_symbols([swift]);
    let expected: BTreeSet<String> = [
        "_leading_underscore_3",
        "app_hook_example",
        "app_hook_spaced",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(symbols, expected);

    let flags = release_link_flags(false, &symbols);
    assert!(
        !flags.iter().any(|a| a == "-no_exported_symbols"),
        "expected explicit exports instead of -no_exported_symbols: {flags:?}"
    );
    let exported: Vec<&str> = flags
        .windows(4)
        .filter(|w| w[0] == "-Xlinker" && w[1] == "-exported_symbol" && w[2] == "-Xlinker")
        .map(|w| w[3].as_str())
        .collect();
    assert_eq!(
        exported,
        vec![
            "_main",
            "__leading_underscore_3",
            "_app_hook_example",
            "_app_hook_spaced"
        ]
    );

    let with_main: BTreeSet<String> = ["main", "app_hook_example"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let main_flags = release_link_flags(true, &with_main);
    let main_exports: Vec<&str> = main_flags
        .windows(4)
        .filter(|w| w[0] == "-Xlinker" && w[1] == "-exported_symbol" && w[2] == "-Xlinker")
        .map(|w| w[3].as_str())
        .collect();
    assert_eq!(main_exports, vec!["_main", "_app_hook_example"]);
}

#[cfg(target_os = "macos")]
#[test]
fn release_linked_binary_preserves_cdecl_exports_and_strips_dead_symbols() {
    use std::{fs, process::Command};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .unwrap();
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8(sdk_out.stdout).unwrap().trim().to_owned();
    let triple = exact_macos::build::swift_target_triple(exact_macos::DEFAULT_MIN_OS);

    let app_swift = r#"import Darwin
@main
struct App {
    static func main() {
        let mainOnly = UnsafeMutableRawPointer(bitPattern: -5)
        guard let h1 = dlsym(mainOnly, "app_hook_example"),
              let h2 = dlsym(mainOnly, "module_hook_example"),
              dlsym(mainOnly, "unrelated_dead_helper") == nil
        else {
            fatalError("unexpected dlsym result")
        }
        let f1 = unsafeBitCast(h1, to: (@convention(c) () -> Int32).self)
        let f2 = unsafeBitCast(h2, to: (@convention(c) () -> Int32).self)
        print("\(f1()):\(f2())")
    }
}
"#;
    let hook_swift = r#"@_cdecl("app_hook_example")
public func appHookExample() -> Int32 { 42 }

public func unrelatedDeadHelper() -> Int32 { 99 }
"#;
    let mod_swift = r#"@_cdecl("module_hook_example")
public func moduleHookExample() -> Int32 { 77 }

public func deadModuleHelper() -> Int32 { 88 }
"#;
    let app_path = dir.join("App.swift");
    let hook_path = dir.join("AppHook.swift");
    let mod_path = dir.join("ModuleHook.swift");
    fs::write(&app_path, app_swift).unwrap();
    fs::write(&hook_path, hook_swift).unwrap();
    fs::write(&mod_path, mod_swift).unwrap();

    let host_obj = dir.join("host_swift.o");
    let compile_host = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-target",
            &triple,
            "-sdk",
            &sdk,
            "-parse-as-library",
            "-swift-version",
            "5",
            "-whole-module-optimization",
        ])
        .args(release_swift_flags())
        .args([&app_path, &hook_path])
        .arg("-o")
        .arg(&host_obj)
        .output()
        .unwrap();
    assert!(
        compile_host.status.success(),
        "compile host_swift.o failed: {}",
        String::from_utf8_lossy(&compile_host.stderr)
    );

    let mod_archive = dir.join("libLocalHook.a");
    let compile_mod = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-Osize",
            "-whole-module-optimization",
            "-swift-version",
            "6",
            "-module-name",
            "LocalHook",
            "-sdk",
            &sdk,
            "-target",
            &triple,
            "-emit-library",
            "-static",
        ])
        .arg(&mod_path)
        .arg("-o")
        .arg(&mod_archive)
        .output()
        .unwrap();
    assert!(
        compile_mod.status.success(),
        "compile libLocalHook.a failed: {}",
        String::from_utf8_lossy(&compile_mod.stderr)
    );

    let symbols = collect_cdecl_symbols([hook_swift, mod_swift]);
    let bin = dir.join("release_app");
    let link = Command::new("xcrun")
        .args([
            "--sdk", "macosx", "swiftc", "-target", &triple, "-sdk", &sdk,
        ])
        .arg(&host_obj)
        .args(["-Xlinker", "-dead_strip"])
        .args(release_link_flags(false, &symbols))
        .arg("-L")
        .arg(dir)
        .arg("-lLocalHook")
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "release link failed: {}",
        String::from_utf8_lossy(&link.stderr)
    );
    let strip = Command::new("/usr/bin/strip")
        .args(["-S", "-x"])
        .arg(&bin)
        .output()
        .unwrap();
    assert!(strip.status.success());
    let sign = Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bin)
        .output()
        .unwrap();
    assert!(sign.status.success());

    let exports_out = Command::new("/usr/bin/dyld_info")
        .args(["-exports"])
        .arg(&bin)
        .output()
        .unwrap();
    assert!(exports_out.status.success());
    let exports = String::from_utf8_lossy(&exports_out.stdout);
    for expected in ["_main", "_app_hook_example", "_module_hook_example"] {
        assert!(exports.contains(expected), "missing {expected}: {exports}");
    }
    assert!(!exports.contains("unrelatedDeadHelper"), "{exports}");
    assert!(!exports.contains("deadModuleHelper"), "{exports}");

    let nm_out = Command::new("/usr/bin/nm").arg(&bin).output().unwrap();
    assert!(nm_out.status.success());
    let nm_text = String::from_utf8_lossy(&nm_out.stdout);
    assert!(!nm_text.contains("unrelatedDeadHelper"), "{nm_text}");
    assert!(!nm_text.contains("deadModuleHelper"), "{nm_text}");

    let run = Command::new(&bin).output().unwrap();
    assert!(
        run.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42:77");

    // Without @_cdecl hooks, release_link_flags keeps -no_exported_symbols (0 exported symbols).
    let no_hook_bin = dir.join("release_no_hooks");
    let link_plain = Command::new("xcrun")
        .args([
            "--sdk", "macosx", "swiftc", "-target", &triple, "-sdk", &sdk,
        ])
        .arg(&host_obj)
        .args(["-Xlinker", "-dead_strip"])
        .args(release_link_flags(false, &BTreeSet::new()))
        .arg("-o")
        .arg(&no_hook_bin)
        .output()
        .unwrap();
    assert!(link_plain.status.success());
    let plain_exports = Command::new("/usr/bin/dyld_info")
        .args(["-exports"])
        .arg(&no_hook_bin)
        .output()
        .unwrap();
    assert!(plain_exports.status.success());
    let plain_text = String::from_utf8_lossy(&plain_exports.stdout);
    assert!(!plain_text.contains("_app_hook_example"), "{plain_text}");
    assert!(!plain_text.contains("_main"), "{plain_text}");
}
