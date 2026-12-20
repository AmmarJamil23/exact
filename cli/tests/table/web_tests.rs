use super::run;

#[test]
fn web_tests_preflight_the_whole_case_before_launch() {
    let suite = br#"test "point" on web
  tap "go"
  tap "go" at 3 5
  clock settle
test "fault"
  fail call "undeclared" as unavailable times 1
test "device" on ios
  back
"#;
    let (out, _) = run(
        "exact test web screen.test.contract",
        &[("app.contract", b"broken"), ("screen.test.contract", suite)],
    );
    assert_eq!(out.exit_code, 1, "{out:?}");
    assert_eq!(out.findings.len(), 3);
    for (i, (line, reason)) in [(3, "tap"), (6, "fail"), (7, "ios")]
        .into_iter()
        .enumerate()
    {
        let row = &out.result["tests"][i];
        let finding = &out.findings[i];
        assert_eq!(finding.id, "verify.incomplete");
        let range = finding.range.as_ref().unwrap();
        assert_eq!(range.file, "screen.test.contract");
        assert_eq!(range.line, line);
        let why = row["unknown"].as_str().unwrap();
        assert!(
            why.contains(reason) && why.contains(&format!(":{line}:")),
            "{why}"
        );
        assert!(finding.message.contains(why));
        assert_eq!(row["inputs"], serde_json::json!([]));
        assert!(row["checkpoint"].is_null());
    }
}

#[test]
fn only_an_explicit_web_host_selects_browser_tests() {
    let suite = b"test \"browser\" on web\n  back\n";
    for (line, root) in [("exact test", ""), ("exact test ./web", "web/")] {
        let (out, _) = run(
            line,
            &[
                (&format!("{root}app.contract"), b"broken"),
                (&format!("{root}app.test.contract"), suite),
            ],
        );
        assert_eq!(
            out.result["tests"][0]["unknown"],
            "requires a host from web"
        );
    }
    let (out, _) = run("exact test ios", &[]);
    assert_eq!(out.findings[0].id, "cli.host-unsupported");
}

#[test]
#[ignore = "uses a real browser and its same-origin history"]
fn standalone_web_tests_use_the_selected_root_and_browser_inputs() {
    let file = br#"use Badge from "../shared/Badge.contract"
routes nav:
  tab home "/":
    detail "/detail"
  tab other "/other"
component Card:
  state query = "start"
  action change(value: string):
    query = value
  action go:
    nav = push(nav, "/detail")
  view:
    column:
      Badge()
      input value=query input=change aria-label="Search" testId="search"
      text query testId="echo"
      text top(nav).name testId="title"
      button "Go" press=go testId="go"
test "edit and return" on web
  expect text "badge" == "Hello"
  type "search" "Exact"
  expect text "echo" == "Exact"
  tap "go"
  expect text "title" == "detail"
  back
  expect text "title" == "home"
test "initial URL"
  at "/other"
  expect text "title" == "other"
test "no previous entry"
  back
"#;
    let (out, _) = run(
        "exact test web components/Card.contract",
        &[
            ("app.contract", b"broken"),
            ("components/Card.contract", file),
            (
                "shared/Badge.contract",
                b"component Badge:\n  view:\n    text \"Hello\" testId=\"badge\"\n",
            ),
        ],
    );
    let rows = &out.result["tests"];
    assert_eq!(out.exit_code, 1, "{out:?}");
    assert_eq!(out.findings.len(), 1, "{out:?}");
    assert_eq!(
        rows[0]["inputs"],
        serde_json::json!(["open /", "type search", "press go", "back"])
    );
    assert_eq!(rows[1]["inputs"], serde_json::json!(["open /other"]));
    assert_eq!(rows[2]["inputs"], serde_json::json!(["open /"]));
    assert!(rows[2]["failures"][0]
        .as_str()
        .unwrap()
        .contains("browser history"));
}
