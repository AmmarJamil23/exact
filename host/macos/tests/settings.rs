//! A minimal settings display still needs the preferences store before its first frame.
use exact_macos::{build::preview_recipe_args, MacosAppConfig};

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
    let swift = exact_macos::build::release_swift_flags();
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

    let signed = exact_macos::build::release_link_flags(false);
    let unsigned = exact_macos::build::release_link_flags(true);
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
    assert!(signed.iter().any(|a| a == "-no_adhoc_codesign"));
    assert!(!unsigned.iter().any(|a| a == "-no_adhoc_codesign"));
    for forbidden in ["-S", "-merge_zero_fill_sections"] {
        assert!(
            !signed.iter().any(|a| a == forbidden),
            "release link flags must not pass {forbidden} before dsymutil/TLS setup"
        );
    }
}
