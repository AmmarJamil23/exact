use super::{finding, finding_sites, run};

#[test]
fn paste_refusal_distinguishes_text_edits_from_image_attachments() {
    let app = br#"component App:
  state v = ""
  action edit(value: string):
    v = value
  action pasted:
    v = "pasted"
  view:
    textarea value=v input=edit paste=pasted aria-label="Note"
"#;
    let files = &[("app.contract", app.as_slice())];
    assert_eq!(run("exact check", files).0.exit_code, 0);
    let (out, _) = run("exact check ios", files);
    let error = finding(&out, "handlers.event.paste").unwrap();
    let range = error.range.as_ref().unwrap();
    assert_eq!((range.line, range.column), (8, 33));
    for term in ["input=", "image/*", "change=", "paste"] {
        assert!(error.message.contains(term), "{error:?}");
    }
    let picker = br#"component App:
  state v = ""
  action edit(value: string):
    v = value
  action picked(files: Picked[]):
    v = "picked"
  view:
    column:
      textarea value=v input=edit aria-label="Note"
      input type="file" accept="image/*" multiple change=picked aria-label="Attach images"
"#;
    let (out, _) = run("exact check ios", &[("app.contract", picker)]);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
}

#[test]
fn selectable_label_names_the_wrap_conflict_and_accepts_the_repair() {
    let label = r#"text "Copy this" user-select="text" font-family="monospace""#;
    let anywhere = r#" overflow-wrap="anywhere""#;
    let check = |s: &str| run("exact check ios", &[("app.contract", s.as_bytes())]).0;
    for (body, at) in [
        (format!("column{anywhere}:\n      {label}"), (4, 24)),
        (format!("{label}{anywhere}"), (3, 22)),
    ] {
        let app = format!("component App:\n  view:\n    {body}\n");
        let refused = check(&app);
        let error = finding(&refused, "value.style.user_select").unwrap();
        let range = error.range.as_ref().unwrap();
        assert_eq!((range.line, range.column), at);
        let rule = &error
            .related
            .first()
            .expect("missing wrap declaration")
            .range;
        assert_eq!(&app[rule.start..rule.end], "overflow-wrap");
        let repair = r#"overflow-wrap="break-word""#;
        for term in [anywhere.trim(), repair] {
            assert!(error.message.contains(term), "{error:?}");
        }
        let fixed = check(
            &app.replace(anywhere, "")
                .replace(label, &format!("{label} {repair}")),
        );
        assert_eq!(fixed.exit_code, 0, "{:?}", fixed.findings);
    }
}

#[test]
fn intersect_refusal_points_to_an_admitted_list_edge() {
    let source = r#"component App:
  state count = 10
  action loadMore:
    count = min(count + 10, 50)
  view:
    list virtualized=true height=200 estimated-item-height=44:
      for i in range(min(count, 50)) key=i:
        text `Row ${i}` height=44 intersect=loadMore
"#;
    let (web, _) = run(
        "exact check web",
        &[
            (
                "app.json",
                br#"{"app":{"id":"com.example.feed","name":"Feed"}}"#,
            ),
            ("app.contract", source.as_bytes()),
        ],
    );
    assert_eq!(web.exit_code, 0, "{:?}", web.findings);
    let (ios, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    let key = "handlers.event.intersect";
    assert_eq!(ios.exit_code, 1);
    assert_eq!(finding_sites(&ios, key), [("app.contract", 8)]);
    let error = finding(&ios, key).unwrap();
    let hint = error.expected.as_deref().expect("intersect repair");
    for term in ["`reachend=`", "`list virtualized=true`", "`scroll=`"] {
        assert!(hint.contains(term), "{error:?}");
    }
    let fixed = source
        .replace(" intersect=loadMore", "")
        .replace("list virtualized", "list reachend=loadMore virtualized");
    let offsets = r#"component App:
  state top = 0
  action moved(x: number, y: number):
    top = y
  view:
    scroll height=200 scroll=moved:
      text `Offset ${top}` height=600
"#;
    for repair in [fixed.as_str(), offsets] {
        let (ios, _) = run("exact check ios", &[("app.contract", repair.as_bytes())]);
        assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
    }
}

#[test]
fn module_refusal_names_only_unlinked_calls_and_explains_the_repair() {
    let entry = br#"use PhotoAsset, pickMedia as attach from "@exact/photos"
use scheduleLocal from "@exact/notifications"
use writeText from "@exact/clipboard"
component Recorder:
  mutation saved as shape PhotoAsset[]
  action record:
    writeText(text="Recording")
    send saved = attach()
    scheduleLocal(id="meal", title="Log a meal")
  view:
    button "Record" press=record
"#;
    let manifest = br#"{
      "app": {"id": "com.example.sample", "name": "Sample"},
      "host": {"ios": {}},
      "packages": ["@exact/photos", "@exact/notifications", "@exact/clipboard"],
      "grants": ["notifications.deliver", "clipboard.write"]
    }"#;
    let (out, _) = run(
        "exact check ios",
        &[("app.json", manifest), ("app.contract", entry)],
    );
    assert_eq!(out.exit_code, 1);
    assert_eq!(
        finding_sites(&out, "modules.send"),
        [("app.contract", 8), ("app.contract", 9)]
    );
    let d = finding(&out, "modules.send").unwrap();
    assert_eq!(out.result["errors"], 1);
    let consequences: Vec<_> = d
        .consequences
        .iter()
        .map(|c| c.actual.as_deref().unwrap())
        .collect();
    assert_eq!(
        consequences,
        [
            "command.scheduleLocal",
            "completion.modules",
            "send.modules"
        ]
    );
    for detail in [
        "no linked provider",
        "`pickMedia` from `@exact/photos`",
        "`scheduleLocal` from `@exact/notifications`",
    ] {
        assert!(d.message.contains(detail), "{d:?}");
    }
    assert!(!d.message.contains("clipboard"));
    let repair = d.expected.as_deref().unwrap();
    assert!(repair.contains("exact module new") && repair.contains("modules/<slug>/ios/"));
    let exact_diag::Action::Command { argv } = &d.fixes[0].action else {
        panic!("expected module help in {d:?}");
    };
    assert_eq!(argv, &["exact", "help", "module"]);
}

#[test]
fn names_the_refused_touch_action_and_admits_each_literal_repair() {
    let source = r#"component App:
  view:
    row touch-action="pan-left pan-y":
      text "Entry"
"#;
    let files = [("app.contract", source.as_bytes())];
    let (out, _) = run("exact check ios", &files);
    assert_eq!(out.exit_code, 1);
    let [error] = out.findings.as_slice() else {
        panic!("{:?}", out.findings)
    };
    let range = error.range.as_ref().unwrap();
    assert_eq!(
        (range.file.as_str(), range.line, range.column),
        ("app.contract", 3, 9)
    );
    assert_eq!(&source[range.start..range.end], "touch-action");
    assert_eq!(
        error.actual.as_deref(),
        Some("host.ios.node.0.style.touch_action")
    );
    assert!(
        error.message.contains(r#"touch-action="pan-left pan-y""#),
        "{error:?}"
    );
    let repair = error.expected.as_deref().unwrap();
    for value in ["auto", "none", "pan-x", "pan-y"] {
        assert!(repair.contains(value), "{repair}");
        let fixed = source.replace("pan-left pan-y", value);
        let (out, _) = run("exact check ios", &[("app.contract", fixed.as_bytes())]);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    }
    let (plan, _) = run("exact build ios --plan", &files);
    let reasons = plan.result["native_reasons"].as_array().unwrap();
    let reason = reasons
        .iter()
        .find(|r| r["kind"] == "uikit_style_unsupported")
        .unwrap();
    let detail = reason["detail"].as_str().unwrap();
    assert!(detail.contains("app.contract:3:9"), "{detail}");
    assert!(
        detail.contains(&error.message) && detail.contains(repair),
        "{detail}"
    );
}

#[test]
fn refused_touch_action_keeps_the_controls_own_error() {
    let app = br#"component App:
  view:
    input type="time" step="30" touch-action="pan-left pan-y" aria-label="Time"
"#;
    let (out, _) = run("exact check ios", &[("app.contract", app)]);
    assert!(finding(&out, "host.ios.node.0.style.touch_action").is_some());
    assert!(finding(&out, "host.ios.time-precision").is_some());
}

#[test]
fn distinguishes_computed_touch_action_from_other_computed_styles() {
    let source = r#"component App:
  state active = false
  state custom = "visible"
  view:
    column:
      row touch-action=(active ? "auto" : "pan-left pan-y")
      row touch-action="pan-y"
"#;
    let overflow = r#"      row overflow-x=(active ? "hidden" : custom)"#;
    let mixed = format!("{source}{overflow}\n");
    let (out, _) = run("exact check ios", &[("app.contract", mixed.as_bytes())]);
    let key = "host.ios.node.1.style.touch_action";
    let refusal = finding(&out, key).unwrap();
    for choice in ["auto", "pan-left pan-y"] {
        assert!(refusal.message.contains(choice), "{refusal:?}");
    }
    assert!(refusal.expected.as_deref().unwrap().contains("literal"));
    assert_eq!(finding_sites(&out, key), [("app.contract", 6)]);
    assert_eq!(
        finding_sites(&out, "style-binding.computed"),
        [("app.contract", 8)]
    );
    assert_eq!(out.result["errors"], 2);
    let (single, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    assert_eq!(single.result["errors"], 1);
    assert!(finding(&single, key).is_some());
}

#[test]
fn ios_warns_only_for_purposes_missing_from_the_selected_providers() {
    let source = br#"use allowed from "local/where"
use scan from "local/camera"
component App:
  mutation answer as shape bool
  action locate:
    send answer = allowed()
  action capture:
    send answer = scan()
  view:
    column:
      button "Locate" press=locate
      button "Scan" press=capture
"#;
    let manifest = br#"{
      "app": {"id": "com.example.map", "name": "Map"},
      "packages": ["local/where", "local/camera"],
      "grants": ["geolocation", "media.camera"],
      "apple": {"permissions": {
        "NSCameraUsageDescription": "Scan an item.",
        "NSMicrophoneUsageDescription": "Record a note.",
        "NSLocationWhenInUseUsageDescription": "Show nearby items."
      }}
    }"#;
    let files: super::Files = &[
        ("app.contract", source),
        ("app.json", manifest),
        (
            "modules/where/module.contract",
            b"module:\n  requires geolocation\n  async allowed() -> bool\n",
        ),
        ("modules/where/ios/Where.swift", b""),
        (
            "modules/camera/module.contract",
            b"module:\n  requires media.camera\n  present scan() -> bool\n",
        ),
        ("modules/camera/ios/Camera.swift", b""),
    ];
    let microphone = "apple.permissions.NSMicrophoneUsageDescription";
    for cmd in ["exact check ios", "exact build ios --release --plan"] {
        let (out, _) = run(cmd, files);
        assert_eq!(out.exit_code, 0, "{cmd}: {:?}", out.findings);
        let [warning] = out.findings.as_slice() else {
            panic!("{cmd} expected one omitted purpose, got {:?}", out.findings);
        };
        assert_eq!(warning.id, "check.warning");
        assert_eq!(warning.actual.as_deref(), Some(microphone));
        assert!(warning.message.contains(microphone));
        assert!(warning.message.contains("Info.plist"));
    }
    assert_eq!(run("exact check ios --strict", files).0.exit_code, 1);
    assert!(run("exact check", files).0.findings.is_empty());

    let mut unused = files.to_vec();
    unused[0].1 = b"component App:\n  view:\n    text \"Items\"\n";
    let (out, _) = run("exact check ios", &unused);
    assert_eq!(out.findings.len(), 3, "{:?}", out.findings);
    assert!(finding(&out, "apple.permissions.NSCameraUsageDescription").is_some());
    let location = "apple.permissions.NSLocationWhenInUseUsageDescription";
    assert!(finding(&out, location).is_some());
    assert!(finding(&out, microphone).is_some());
}

#[test]
fn stateless_fetch_grant_is_one_warning_for_checks_and_mobile_builds() {
    let contract = b"component App:\n  resource answer = probe() as shape string else empty()\n  view:\n    text answer\n";
    let entry = br#"export function probe() { return typeof fetch; }
export const grants = "net.fetch https://api.example.test";"#;
    let files: super::Files = &[("app.contract", contract), ("app.ts", entry)];
    for cmd in [
        "exact check",
        "exact check ios",
        "exact check android",
        "exact build ios --plan",
        "exact build android --plan",
    ] {
        let (out, _) = run(cmd, files);
        assert_eq!(out.exit_code, 0, "{cmd}: {:?}", out.findings);
        assert_eq!(out.findings.len(), 1, "{cmd}: {:?}", out.findings);
        assert_eq!(out.findings[0].id, "check.warning");
        assert_eq!(
            finding_sites(&out, "[grant-stateless-fetch]"),
            [("app.ts", 2)]
        );
    }
    let (strict, _) = run("exact build ios --plan --strict", files);
    assert_eq!(strict.exit_code, 1);
    assert_eq!(strict.findings[0].id, "check.warning");
    let plain = b"component App:\n  view:\n    text \"Ready\"\n";
    let (out, _) = run("exact check ios", &[("app.contract", plain), files[1]]);
    assert!(out.findings.is_empty(), "{:?}", out.findings);
}

#[test]
fn account_plan_reports_each_refused_use_instead_of_the_collection() {
    let app = include_str!("../../../contract/tests/fixtures/account/app.contract").replace(
        "text profile.subject",
        r#"text profile.subject user-select="text" overflow-wrap="anywhere""#,
    );
    let manifest = include_bytes!("../../../contract/tests/fixtures/account/app.json").as_slice();
    let check = |s: &str| {
        let files = [("app.contract", s.as_bytes()), ("app.json", manifest)];
        run("exact check ios", &files).0
    };
    let both = app.replace("column:", "column id=\"status\":").replace(
        "  action signIn:",
        "  action signIn:\n    openURL(\"https://example.com/\", \"status\")",
    );
    let refused = check(&both);
    assert_eq!(refused.exit_code, 1);
    for (key, token) in [
        ("value.style.user_select", "user-select"),
        ("command.openURL.reply", "openURL"),
    ] {
        let issue = finding(&refused, key).unwrap_or_else(|| panic!("{:?}", refused.findings));
        let range = issue.range.as_ref().unwrap();
        assert_eq!(&both[range.start..range.end], token);
    }
    assert_eq!(check(&app.replace("anywhere", "break-word")).exit_code, 0);
}

#[test]
fn hidden_box_repair_points_to_the_text_leaf() {
    let check = |container: &str, label: &str| {
        let app = format!(
            r#"component App:
  view:
    column:
      column position="absolute" width=10 height=1{container}:
        text "Gap"{label}
      text "Today"
"#
        );
        run("exact check ios", &[("app.contract", app.as_bytes())]).0
    };
    let hidden = r#" visibility="hidden""#;
    let out = check(hidden, "");
    let key = "value.style.visibility";
    assert_eq!(finding_sites(&out, key), [("app.contract", 4)]);
    let hint = finding(&out, key)
        .unwrap()
        .expected
        .as_deref()
        .expect("visibility repair");
    assert!(
        hint.contains(hidden.trim()) && hint.contains("`text`") && hint.contains("border"),
        "{hint}"
    );
    let fixed = check("", hidden);
    assert_eq!(fixed.exit_code, 0, "{:?}", fixed.findings);
}
