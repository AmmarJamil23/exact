//! Mac desktop opt-ins, LLP 1115.002.
use exact_macos::{plist::render_info_plist, MacosAppConfig};
use serde_json::{json, Value};

fn config(workspace: Value) -> Result<MacosAppConfig, String> {
    MacosAppConfig::parse_json(
        &json!({"host":{"macos":{"workspace":workspace}}}).to_string(),
        "sample",
    )
}

fn shelf_manifest() -> Value {
    serde_json::from_str(include_str!("menus/shelf/app.json")).unwrap()
}

fn workspace() -> Value {
    shelf_manifest()["host"]["macos"]["workspace"].clone()
}

#[test]
fn seeded_workspace_requires_one_unique_binding_per_divider() {
    for (key, bad) in [
        ("dividers", json!(["only"])),
        ("panes", json!(["source", "source", "detail"])),
        ("rows", json!("body")),
        ("documentTitle", json!(" ")),
        ("documentField", json!(false)),
        ("unknown", json!(1)),
    ] {
        let mut input = workspace();
        input[key] = bad;
        assert!(config(input).is_err(), "accepted malformed {key}");
    }
}

#[test]
fn window_flags_are_independent_and_opt_in() {
    use exact_macos::build::{emit_links, select_for_plan};

    let plan = contract::compile("component App:\n  view:\n    text \"Window\"\n").unwrap();
    let parse = |window: &Value| {
        let input = json!({"host":{"macos":{"window":window}}});
        MacosAppConfig::parse_json(&input.to_string(), "sample")
    };
    for window in [
        json!({}),
        json!({"keepRunning":false, "compactToolbar":false}),
        json!({"keepRunning":true}),
        json!({"compactToolbar":true}),
        json!({"keepRunning":true, "compactToolbar":true}),
    ] {
        let config = parse(&window).unwrap();
        let keep = window["keepRunning"] == true;
        assert_eq!(config.window.keep_running, keep);
        let xml = render_info_plist(&config).unwrap();
        for key in ["keepRunning", "compactToolbar"] {
            let tag = format!("<key>{key}</key>");
            assert_eq!(xml.contains(&tag), window[key] == true);
        }
        let (_, links) = emit_links(&select_for_plan(&plan, &config, true));
        assert_eq!(links.contains("applicationShouldHandleReopen"), keep);
        assert_eq!(links.matches("func refreshMacDock(").count(), 1);
        assert!(!links.contains("unifiedCompact"));
    }
    for key in ["keepRunning", "compactToolbar"] {
        for bad in [json!(null), json!(1), json!("true")] {
            assert!(parse(&json!({(key):bad}))
                .unwrap_err()
                .contains(&format!("window.{key}")));
        }
    }
}

#[test]
fn accessory_launch_is_explicit_and_excludes_document_windows() {
    let parse = |macos, mode| {
        MacosAppConfig::parse_json(
            &json!({"host":{"macos":macos},"launch_handler":{"client_mode":mode}}).to_string(),
            "sample",
        )
    };
    for (policy, expected) in [
        (json!({}), false),
        (json!({"activationPolicy":"regular"}), false),
        (json!({"activationPolicy":"accessory"}), true),
        (json!({"activationPolicy":"regularWhenOpen"}), true),
    ] {
        let dynamic = policy["activationPolicy"] == "regularWhenOpen";
        let config = parse(policy, json!(["navigate-existing", "navigate-new"])).unwrap();
        let plist = render_info_plist(&config).unwrap();
        assert_eq!(plist.contains("<key>ExactDockWhenOpen</key>"), dynamic);
        assert_eq!(
            plist.contains("<key>LSUIElement</key>\n  <true/>"),
            expected
        );
    }
    for bad in [json!(null), json!(true), json!("hidden")] {
        assert!(parse(json!({"activationPolicy":bad}), json!("auto"))
            .unwrap_err()
            .contains("activationPolicy"));
    }
    for new in [json!("navigate-new"), json!(["unknown", "navigate-new"])] {
        for policy in ["accessory", "regularWhenOpen"] {
            assert!(parse(json!({"activationPolicy":policy}), new.clone())
                .unwrap_err()
                .contains("manifest-accessory-documents"));
        }
        assert!(parse(json!({}), new).is_ok());
    }
}

#[test]
fn only_workspace_apps_declare_the_document_class() {
    let standard = render_info_plist(&MacosAppConfig::defaults_for("hello")).unwrap();
    assert!(!standard.contains("CFBundleDocumentTypes"));
    assert!(!standard.contains("ExactWorkspace"));
    let mut input = workspace();
    input["documentTitle"] = json!("file&title");
    let desktop = render_info_plist(&config(input).unwrap()).unwrap();
    assert!(desktop.contains("ExactTextDocument"));
    assert!(desktop.contains("file&amp;title"));
}

#[cfg(target_os = "macos")]
fn run_swift(dir: &std::path::Path, sources: &[&str]) {
    use std::process::Command;
    let bin = dir.join("check");
    let status = Command::new("xcrun")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["swiftc", "-o"])
        .arg(&bin)
        .args(sources)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(Command::new(bin).status().unwrap().success());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "executes the native Swift rules without a window server"]
fn seeded_workspace_native_rules() {
    let dir = tempfile::tempdir().unwrap();
    let rules = "swift/WorkspaceRules.swift";
    run_swift(dir.path(), &[rules, "tests/WorkspaceRulesTests.swift"]);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "executes native AppKit layer, placement, key-listener and scroll-extent parity"]
fn appkit_hot_path_layer_placement_keys_and_scroll_extent_parity() {
    use exact_macos::build::{emit_links, select_for_plan};
    // Exercise the generated fallbacks for a plain scroll without placement rows or pins.
    let plan =
        contract::compile("component App:\n  view:\n    scroll height=180:\n      text \"Row\"\n")
            .unwrap();
    let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("plain"), true);
    assert!(selected.scroll && !selected.native_hints && !selected.pinned_headers);
    let (_, plain) = emit_links(&selected);
    let start = plain.find("struct MacHeaderFace").unwrap();
    let end = plain.find("func applyMacSectionHeaders(").unwrap();
    let headers = &plain[start..end + plain[end..].find('\n').unwrap()];
    let scroll_links = plain
        .lines()
        .filter(|line| {
            line.contains("func appList")
                || line.contains("func setAppScrollActive(")
                || line.contains("typealias MacGeometryClip")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let host = include_str!("../swift/SessionView.swift");
    let focus = &host[host.find("  func acceptsMacEditor(").unwrap()
        ..host.find("  func deliverMacNodeFocus(").unwrap()];
    let text = include_str!("../swift/Text.swift");
    let zoom = include_str!("../swift/PageZoom.swift");
    let appearance = &text[text.find("func macViewAppearance(").unwrap()..];
    let links = include_str!("../src/links_optional.rs");
    let alias = "typealias MacKeyListeners = MacProjectionIndex<UInt32>";
    let keys = &links[links.find(alias).unwrap()..];
    let (key_sync, _) = keys.split_once("\n\"#").unwrap();
    use exact_scene::shadow::{encode_base64_wire, ShadowLayer};
    let outer = ShadowLayer {
        inset: false,
        offset_x: 1.,
        offset_y: 2.,
        blur: 8.,
        spread: 1.5,
        light_rgba: 0x28,
        dark_rgba: 0x55,
    };
    let wire = encode_base64_wire(&[outer]).unwrap();
    let inset = ShadowLayer {
        inset: true,
        ..outer
    };
    let layered = encode_base64_wire(&[
        inset,
        outer,
        ShadowLayer {
            offset_x: -3.,
            ..inset
        },
    ])
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    std::fs::write(
        &source,
        [
            &zoom[zoom.find("@MainActor func macRasterScale(").unwrap()..],
            include_str!("../swift/IdentifiedView.swift"),
            include_str!("../swift/Borders.swift"),
            include_str!("../swift/Controls.swift"),
            include_str!("../swift/TabStrip.swift"),
            include_str!("../swift/WorkspaceRules.swift"),
            &scroll_links,
            include_str!("../swift/Scroll.swift"),
            include_str!("../swift/ScrollReports.swift"),
            include_str!("../swift/StripReader.swift"),
            include_str!("../swift/DeferredDisplays.swift"),
            include_str!("../swift/NoInspectorReader.swift"),
            headers,
            include_str!("../swift/GroupedLines.swift"),
            include_str!("../swift/DocumentMotion.swift"),
            include_str!("../swift/Applier.swift"),
            appearance,
            key_sync,
            "extension SessionView {",
            focus,
            "}",
            include_str!("../swift/Router.swift"),
            include_str!("../swift/Transform.swift"),
            include_str!("../swift/BitmapCache.swift"),
            include_str!("../swift/BoxShadow.swift"),
            exact_scene::SHADOW_SWIFT,
            &format!("let shadowWire = {wire:?}, layeredWire = {layered:?}"),
            &format!(
                "let macDisplayNoneMask: UInt32 = {}\n\
                 let macSelectedMask: UInt32 = {}\n\
                 let macCheckedMask: UInt32 = {}",
                exact_scene::state::DISPLAYNONE,
                exact_scene::state::SELECTED,
                exact_scene::state::CHECKED
            ),
            include_str!("HiddenViews.swift"),
            include_str!("HotPathReuse.swift"),
            include_str!("HotPathParity.swift"),
        ]
        .join("\n"),
    )
    .unwrap();
    run_swift(dir.path(), &[source.to_str().unwrap()]);
}

#[test]
fn seeded_workspace_requires_mounted_control_kinds() {
    let plan = contract::compile(include_str!("menus/shelf/app.contract")).unwrap();
    config(workspace())
        .unwrap()
        .validate_workspace(&plan)
        .unwrap();
    for (a, b) in [
        ("/dividers/0", "/panes/0"),
        ("/rows", "/documentField"),
        ("/documentTitle", "/panes/2"),
    ] {
        let mut wrong = workspace();
        let first = wrong.pointer(a).unwrap().clone();
        let second = wrong.pointer(b).unwrap().clone();
        *wrong.pointer_mut(a).unwrap() = second;
        *wrong.pointer_mut(b).unwrap() = first;
        assert!(
            config(wrong).unwrap().validate_workspace(&plan).is_err(),
            "accepted swapped {a} and {b}"
        );
    }
    let mut missing = workspace();
    missing["rows"] = json!("absent");
    assert!(config(missing).unwrap().validate_workspace(&plan).is_err());
}

#[test]
fn only_dynamic_workspaces_link_file_window_callbacks() {
    let plan = contract::compile(include_str!("menus/shelf/app.contract")).unwrap();
    let mut input = shelf_manifest();
    for policy in ["regular", "accessory", "regularWhenOpen"] {
        input["host"]["macos"]["activationPolicy"] = json!(policy);
        let config = MacosAppConfig::parse_json(&input.to_string(), "Shelf").unwrap();
        config.validate_workspace(&plan).unwrap();
        let (_, swift) = exact_macos::build::emit_links(&exact_macos::build::select_for_plan(
            &plan, &config, true,
        ));
        let dynamic = policy == "regularWhenOpen";
        assert_eq!(swift.contains("ExactDockWhenOpen"), dynamic);
        assert_eq!(
            swift.contains("override func removeWindowController("),
            dynamic
        );
    }
}

#[test]
fn only_a_window_registry_with_declared_sizes_needs_the_name_lookup() {
    use exact_macos::build::{host_sources, select_for_plan};
    let sized = MacosAppConfig::parse_json(include_str!("menus/links/app.json"), "Links").unwrap();
    let mut plain = sized.clone();
    plain.named_windows.clear();
    for (source, extra) in [
        (include_str!("../../../apps/hello/app.contract"), 0),
        (include_str!("menus/links/app.contract"), 1),
    ] {
        let plan = contract::compile(source).unwrap();
        let files = |config| {
            let selected = select_for_plan(&plan, config, true);
            host_sources(&selected, ".".as_ref(), false)
        };
        let mut paths = files(&sized);
        let n = paths.len();
        paths.retain(|p| !p.ends_with("NamedWindowSizes.swift"));
        assert_eq!(n - paths.len(), extra);
        assert_eq!(paths, files(&plain));
    }
}

#[test]
fn seeded_named_window_bounds_reach_the_bundle_independently() {
    let mut manifest: Value = serde_json::from_str(include_str!("menus/links/app.json")).unwrap();
    let parse = |input: &Value| MacosAppConfig::parse_json(&input.to_string(), "links");
    let xml = render_info_plist(&parse(&manifest).unwrap()).unwrap();
    let key = "<key>named</key>";
    let (main, settings) = xml.split_once(key).expect("missing Settings bounds");
    assert!(main.contains("<real>1140</real>") && main.contains("<real>820</real>"));
    assert!(settings.trim_start().starts_with("<dict>"));
    assert!(settings.contains("<key>settings</key>"));
    assert!(settings.contains("<real>560</real>") && settings.contains("<real>520</real>"));
    for (key, bad) in [
        ("minWidth", json!(541)),
        ("height", json!(0)),
        ("width", json!("540")),
        ("keepRunning", json!(true)),
    ] {
        let mut invalid = manifest.clone();
        invalid["host"]["macos"]["window"]["named"]["settings"][key] = bad;
        assert!(parse(&invalid).unwrap_err().contains("named"));
    }
    manifest["host"]["macos"]["activationPolicy"] = json!("regularWhenOpen");
    let config = parse(&manifest).unwrap();
    let dynamic = render_info_plist(&config).unwrap();
    assert!(dynamic.contains("<key>ExactDockWhenOpen</key>"));
    assert_eq!(dynamic.split_once(key).unwrap().1, settings);
    let plan = contract::compile(include_str!("menus/links/app.contract")).unwrap();
    let selected = exact_macos::build::select_for_plan(&plan, &config, true);
    let (_, links) = exact_macos::build::emit_links(&selected);
    assert!(links.contains("@MainActor func drainAppWindowIntents("));
    assert!(links.contains("ExactDockWhenOpen"));
    assert!(!links.contains("override func removeWindowController("));
    let size = manifest["host"]["macos"]["window"]["named"]["settings"].take();
    let mut plist = |named| {
        manifest["host"]["macos"]["window"]["named"] = named;
        render_info_plist(&parse(&manifest)?)
    };
    let xml = plist(json!({"compose&send":size, "cafe":size, "café":size})).unwrap();
    assert!(xml.contains("<key>compose&amp;send</key>"));
    assert!(!plist(json!({})).unwrap().contains("<key>named</key>"));
    let mut bad = |names| assert!(plist(names).unwrap_err().contains("named"));
    bad(json!({"settings":{"width":540}}));
    bad(json!({"café":size, "cafe\u{301}":size}));
    for key in ["main", "_blank", "window-2", "\u{fffe}", "\u{ffff}"] {
        bad(json!({(key):size}));
    }
}
