use super::*;

const SHARED: &str = r##"type Page = { platform: string }
style Hot:
  :hover:
    color="#008800"
  :focus-visible:
    color="#880000"
component App:
  resource page = exactPage() as shape Page
  state busy = false
  action load:
    busy = true
  view:
    column:
      if "web" == page.platform:
        button "Load" appearance="none" class=Hot press=load
      if page.platform == "ios":
        scroll height=120 refresh=load refreshing=busy:
          text "Pull"
      text "end"
"##;

const MANIFEST: &[u8] = br#"{"name":"Shell","app":{"id":"dev.exact.shell","name":"Shell"}}"#;

fn check(host: &str, source: &str) -> Envelope {
    run(
        &format!("exact check {host}"),
        &[("app.contract", source.as_bytes()), ("app.json", MANIFEST)],
    )
    .0
}

#[test]
fn platform_admission() {
    for host in ["", "web", "ios", "android", "macos"] {
        let out = check(host, SHARED);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
    }
}

#[test]
fn platform_reachable_refusals() {
    for host in ["ios", "android"] {
        let out = check(
            host,
            &SHARED.replace(
                "if \"web\" == page.platform:",
                "if page.platform != \"web\":",
            ),
        );
        assert_eq!(finding_sites(&out, "table.looks"), [("app.contract", 15)]);
    }
    let out = check("web", &SHARED.replace("== \"ios\"", "!= \"ios\""));
    assert!(out
        .findings
        .iter()
        .any(|f| f.message.contains("refreshing") && f.range.as_ref().unwrap().line == 17));
}

#[test]
fn platform_neutral_checks_both_arms() {
    for (from, to, error) in [
        ("\"ios\"", "\"wbe\"", "wbe"),
        ("refreshing=busy", "refreshing=unknown", "unknown"),
        ("height=120", "height=\"bad-unit\"", "bad-unit"),
        ("height=120", "height=busy", "bool"),
        ("refreshing=busy", "refreshing=1", "bool"),
        ("busy = true", "busy = 1", "bool"),
    ] {
        for host in ["", "web"] {
            let out = check(host, &SHARED.replace(from, to));
            assert!(
                out.findings.iter().any(|f| f.message.contains(error)),
                "{host} {to}: {:?}",
                out.findings
            );
        }
    }
}

#[test]
fn platform_client_shell_ships_one_arm() {
    let app = Scratch::new(&[
        (
            "app.contract",
            include_bytes!("../../../contract/cli/tests/fixtures/page-platform/app.contract"),
        ),
        (
            "app.json",
            include_bytes!("../../../contract/cli/tests/fixtures/page-platform/app.json"),
        ),
    ]);
    let out = app.0.join("out");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.0.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let script = std::fs::read_dir(out.join("assets"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    for path in [script, out.join("index.html")] {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("WebWrap") && !text.contains("NativeWrap"),
            "{path:?}"
        );
        assert_eq!(text.matches("SlotFill").count(), 1);
    }
}

#[test]
fn platform_android_image_preflight_uses_selected_sources() {
    let source = SHARED.replace(
        "button \"Load\" appearance=\"none\" class=Hot press=load",
        "image \"assets/cover.svg\" aria-label=\"Cover\"",
    );
    let check = |source: &str| {
        run(
            "exact check android",
            &[
                ("app.contract", source.as_bytes()),
                ("assets/cover.svg", br#"<svg width="10" height="10"/>"#),
            ],
        )
        .0
    };
    let out = check(&source);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    assert_eq!(
        finding_sites(
            &check(&source.replace(
                "if \"web\" == page.platform:",
                "if page.platform != \"web\":"
            )),
            "[android-svg-image]"
        ),
        [("app.contract", 15)]
    );
}

#[test]
fn platform_publication_checks_dead_arm() {
    for (from, to) in [
        (r#"text "Pull""#, "text unknown"),
        ("height=120", "height=\"bad-unit\""),
        ("height=120", "height=busy"),
        ("text \"Pull\"", "text busy"),
        ("text \"Pull\"", "text ("),
        ("text \"Pull\"", "text (busy + 1)"),
        (
            "text \"Pull\"",
            "if page.platform == \"wbe\":\n            text \"typo\"",
        ),
    ] {
        let source = SHARED
            .replace(" refresh=load refreshing=busy", "")
            .replace(from, to);
        let app = Scratch::new(&[("app.contract", source.as_bytes()), ("app.json", MANIFEST)]);
        let out = app.0.join("out");
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.0.clone(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(result.exit_code, 1, "{source} {:?}", result.findings);
        assert!(!out.join("index.html").exists());
    }
}

const COVER: &[u8] = br#"<svg width="10" height="10"/>"#;

#[test]
fn platform_import_alias_is_not_a_page_fact() {
    let (out, _) = run(
        "exact check android",
        &[
            (
                "app.contract",
                br#"use facts as exactPage, Page from "local/device"
component App:
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform == "web":
        image "assets/cover.svg" aria-label="Cover"
      text "Ready"
"#,
            ),
            (
                "app.json",
                br#"{"app":{"name":"Device","id":"dev.exact.device"},"packages":["local/device"]}"#,
            ),
            (
                "modules/device/module.contract",
                br#"type Page = { platform: string }
module:
  value facts: Page
"#,
            ),
            ("modules/device/android/Device.kt", b""),
            ("assets/cover.svg", COVER),
        ],
    );
    assert_eq!(
        finding_sites(&out, "[android-svg-image]"),
        [("app.contract", 7)]
    );
}

#[test]
fn platform_preflight_sees_spliced_members() {
    let (out, _) = run(
        "exact check android",
        &[
            (
                "app.contract",
                br#"component App:
  members "./article.contract"
  view:
    column:
      if "web" == page.platform:
        image "assets/hero.svg" aria-label="Cover"
      text "Ready"
"#,
            ),
            (
                "article.contract",
                br#"type Page = { platform: string }
members App:
  resource page = exactPage() as shape Page
"#,
            ),
            ("assets/hero.svg", COVER),
        ],
    );
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
}

#[test]
fn platform_discarded_fill_skips_image_admission() {
    let check_image = |source: &str| {
        run(
            "exact check android",
            &[
                ("app.contract", source.as_bytes()),
                ("assets/cover.svg", COVER),
            ],
        )
        .0
    };
    for source in [
        r#"type Page = { platform: string }
component App:
  view:
    Frame():
      image "assets/cover.svg" aria-label="Cover"
component Frame:
  slot
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform == "web":
        children
      else:
        text "Other"
"#,
        r#"type Page = { platform: string }
component App:
  view:
    Frame():
      @cover:
        image "assets/cover.svg" aria-label="Cover"
      @fallback:
        text "Other"
component Frame(@cover: view, @fallback: view):
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform == "web":
        @cover
      else:
        @fallback
"#,
    ] {
        let out = check_image(source);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        let reachable = check_image(&source.replace("==", "!="));
        assert!(
            finding(&reachable, "[android-svg-image]").is_some(),
            "{:?}",
            reachable.findings
        );
    }
}

#[test]
fn platform_module_inspect_matches_publication() {
    let source = r#"use item-entry from "local/item-entry"
type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  state value = ""
  action accept(code: string):
    value = code
  view:
    column:
      if page.platform == "web":
        item-entry prompt="Code" entered=accept width=200 height=44
      text value
"#;
    for (op, count) in [("==", 0), ("!=", 1)] {
        let source = source.replace("==", op);
        let (out, app) = run("exact module inspect ios", &[
            ("app.contract", source.as_bytes()),
            ("app.json", br#"{"app":{"name":"Shop","id":"dev.exact.shop"},"packages":["local/item-entry"]}"#),
            ("modules/item-entry/module.contract", include_bytes!("../../../apps/shop/modules/item-entry/module.contract")),
            ("modules/item-entry/ios/ItemEntry.swift", include_bytes!("../../../apps/shop/modules/item-entry/ios/ItemEntry.swift"))
        ]);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&app.0.join("app.contract"), "ios").unwrap()
        else {
            panic!()
        };
        assert_eq!(plan.views.len(), count);
        assert_eq!(
            out.result["surface"]["surface"]["entries"]
                .as_array()
                .unwrap()
                .len(),
            count,
            "{}",
            out.result
        );
    }
}

#[test]
fn platform_packaging_and_saved_admission_use_the_selected_host() {
    let app = Scratch::new(&[
        ("app.json", MANIFEST),
        (
            "app.contract",
            br#"type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform == "web":
        image "assets/cover.svg" aria-label="Cover"
      text "Ready"
"#,
        ),
        ("assets/cover.svg", COVER),
    ]);
    for host in ["web", "ios"] {
        let contract::PortCompiled::Ordinary(plan, map) =
            contract::compile_path_ported_for_target(&app.0.join("app.contract"), host).unwrap()
        else {
            panic!()
        };
        assert_eq!(map.bundled_svg_images().count(), usize::from(host == "web"));
        let bytes = plan.encode();
        let path = app.0.join("saved.plan");
        let sidecar = contract::saved_package_admission(&bytes, &map, None);
        std::fs::write(contract::package_admission_path(&path), sidecar).unwrap();
        let replay = contract::admit_saved_web_plan(&plan, &bytes, &path, &app.0, None, &[]);
        assert_eq!(replay.is_ok(), host == "web");
        if let Err(errors) = replay {
            assert!(errors[0].message.contains("ios"), "{errors:?}");
        }
    }
}

#[test]
fn platform_dynamic_page_uses_the_original_snapshot() {
    let app = Scratch::new(&[
        ("app.json", MANIFEST),
        (
            "app.contract",
            br#"type Page = { platform: string, onLine: bool }
component App:
  resource page = exactPage() as shape Page
  derive isWeb = page.platform == "web"
  view:
    column:
      text (page.onLine ? "Online" : "Offline")
      text page.platform
      if isWeb:
        text "Browser"
"#,
        ),
    ]);
    let out = app.0.join("out");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.0.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let (initial, activation) = html.split_once("<script>").unwrap();
    assert!(
        initial.contains(">Offline<") && !initial.contains(">web<"),
        "{initial}"
    );
    assert!(activation.contains("platformSample"));
}

#[test]
fn platform_checks_expanded_structure_before_selection() {
    for (view, id) in [
        ("if page.platform == \"ios\":\n      text \"First\"\n    else:\n      text \"Other\"", "lower-root-region"),
        ("column:\n      if page.platform == \"ios\":\n        list listStyle=\"grouped\":\n          text \"Outside section\"", "lower-grouped-list"),
        ("column:\n      if page.platform == \"ios\":\n        option \"No select\"", "lower-option-parent"),
        ("column:\n      if page.platform == \"ios\":\n        hr:\n          text \"Child\"", "lower-void"),
    ] {
        let source = format!("type Page = {{ platform: string }}\ncomponent App:\n  resource page = exactPage() as shape Page\n  view:\n    {view}\n");
        let app = Scratch::new(&[("app.contract", source.as_bytes())]);
        for host in [None, Some("web")] {
            let mut session = contract::CompileSession::new();
            let path = app.0.join("app.contract");
            let result = match host {
                Some(name) => session.compile_path_ported_for_target(&path, name),
                None => session.compile_path_ported(&path),
            };
            let errors = result.err().expect(&source);
            assert!(errors.iter().any(|e| e.id == id), "{source} {errors:?}");
        }
    }
}
