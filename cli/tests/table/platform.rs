use super::*;

const SHARED: &str = r##"type Page = { platform: string }
style Hot:
  :hover:
    color="#008800"
  :focus-visible:
    color="#880000"
component App:
  resource page = exactPage() as shape Page
  derive isWeb = page.platform == "web"
  state busy = false
  action load:
    busy = true
  view:
    column:
      if isWeb:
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
        let out = check(host, &SHARED.replace("if isWeb:", "if !isWeb:"));
        assert_eq!(finding_sites(&out, "table.looks"), [("app.contract", 16)]);
    }
    let out = check("web", &SHARED.replace("== \"ios\"", "!= \"ios\""));
    assert!(out
        .findings
        .iter()
        .any(|f| f.message.contains("refreshing") && f.range.as_ref().unwrap().line == 18));
}

#[test]
fn platform_neutral_checks_both_arms() {
    for (from, to, error) in [
        ("\"ios\"", "\"wbe\"", "wbe"),
        ("refreshing=busy", "refreshing=unknown", "unknown"),
        ("height=120", "height=\"bad-unit\"", "bad-unit"),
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
fn platform_forwarded_condition_explains_admission() {
    for (decl, call, guard) in [
        ("props", "Child(web=isWeb)", "let yes = web\n      if yes:"),
        ("inject", "Child()", "if web:"),
    ] {
        let child = format!("  provide:\n    web = isWeb\n  view:\n    {call}\ncomponent Child:\n  {decl}:\n    web: bool\n  state busy");
        let source = SHARED
            .replace("  state busy", &child)
            .replace("if isWeb:", guard)
            .replace("if page.platform == \"ios\":", "if !web:");
        for host in ["ios", "web"] {
            let out = check(host, &source);
            assert!(
                out.findings
                    .iter()
                    .any(|f| f.message.contains("not proven false")
                        && f.message.contains("page.platform")),
                "{host} {decl}: {:?}",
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
        assert!(!text.contains("platformSample"));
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
            &check(&source.replace("if isWeb:", "if !isWeb:")),
            "[android-svg-image]"
        ),
        [("app.contract", 16)]
    );
}

#[test]
fn platform_checks_literals_even_in_dead_branches_and_prop_arguments() {
    let bad = SHARED.replace(
        "text \"Pull\"",
        "text (page.platform == \"wbe\" ? \"Pull\" : \"Push\")",
    );
    let passed= SHARED.replace("text \"end\"", "Label(web=(page.platform == \"wbe\"))\ncomponent Label:\n  props:\n    web: bool\n  view:\n    text \"Label\"");
    for source in [bad, passed] {
        let app = Scratch::new(&[("app.contract", source.as_bytes())]);
        let path = app.0.join("app.contract");
        let Err(errors) = contract::compile_path_ported_for_target(&path, "web") else {
            panic!("accepted {source}")
        };
        assert!(
            errors.iter().any(|e| e.id == "type-page-platform"),
            "{errors:?}"
        );
    }
}

#[test]
fn platform_publication_checks_dead_arm() {
    for (from, to) in [
        ("refreshing=busy", "refreshing=unknown"),
        ("height=120", "height=\"bad-unit\""),
        ("text \"Pull\"", "text ("),
    ] {
        let source = SHARED.replace(from, to);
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

#[test]
fn platform_scopes_view_bindings() {
    let local = SHARED.replace(
        "if isWeb:",
        "let os = page.platform\n      if os == \"web\":",
    );
    let out = check("ios", &local);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    let shadow = SHARED
        .replace(
            "  derive isWeb = page.platform == \"web\"",
            "  state user = Page(platform=\"web\")",
        )
        .replace(
            "if isWeb:",
            "let page = user\n      if page.platform == \"web\":",
        );
    let out = check("ios", &shadow);
    assert!(
        out.findings
            .iter()
            .any(|d| d.actual.as_deref() == Some("[type-let-shadow]")),
        "{:?}",
        out.findings
    );
}
