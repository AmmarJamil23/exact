use super::*;

fn run_inline(source: &str) -> exact_op::Outcome {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), source).unwrap();
    exact_test(&dir.0, "app.contract")
}

#[test]
fn seeded_stored_settings_precede_initializers_and_reload_keeps_edits() {
    let limit = exact_plan_observe::PERSIST_LIMIT;
    let full = format!("{}\\n", "ø".repeat((limit - 4) / 2));
    // Each saved number has 101 digits plus a separator.
    let numbers = vec!["1e100"; limit / 102 + 1].join(",");
    let compact = vec!["1.0"; 65_536].join(",");
    let lines = "\\n".repeat(limit / 6 + 1);
    let bound = format!("{limit} bytes");
    let cases = [
        (r#"typo "hello""#, "persist"),
        ("edits 1", "persist"),
        ("draft false", "string"),
        ("tags [true]", "list of string"),
        (r#"values ["Tea"]"#, "list of number"),
        ("owner false", "string or null"),
        (r#"tags ["a","b"]"#, "maximum 1"),
        (&format!(r#"draft ["{lines}"]"#), "string"),
        (&format!(r#"tags ["{lines}","b"]"#), "maximum 1"),
        (&format!(r#"draft "{full}x""#), &bound),
        (&format!("values [{numbers}]"), &bound),
    ];
    let mut source = format!(
        r#"component App:
  state draft = "" persist
  state tags: string[1] = [] persist
  state values: number[] = [] persist
  state owner: string? = none persist
  state total = values.length
  state initial = draft
  state edits = 0
  action edit(value: string):
    draft = value
    edits = edits + 1
  view:
    column testId="root":
      input value=draft input=edit aria-label="Note" testId="note"

test "previous account":
  stored draft "old note"
  stored tags ["work"]
  stored values [{compact}]
  expect state total == 65536
  expect state initial == "old note"
  expect state tags == ["work"]
test "restore before initialization":
  stored draft "unfinished"
  expect state initial == "unfinished"
  expect state tags == []
  type "note" "tea"
  expect state edits == 1
  resize 320x500
  reload
  expect layout "root" width == 320
  expect state initial == "tea"
  expect state edits == 0
  type "note" "coffee"
  reload
  expect state draft == "coffee"
test "fresh install":
  expect state draft == ""
  reload
  expect state draft == ""
test "at the limit":
  stored draft "{full}"
  expect state draft == "{full}"
"#
    );
    for (i, (fixture, _)) in cases.iter().enumerate() {
        source.push_str(&format!("test \"case {i}\":\n  stored {fixture}\n"));
    }
    let out = run_inline(&source);
    assert_eq!(out.text, "15 tests, 0 failed, 11 unknown");
    for (i, (_, reason)) in cases.iter().enumerate() {
        let row = &out.result["tests"][i + 4];
        let why = row["unknown"].as_str().unwrap();
        assert!(why.contains("stored") && why.contains(reason), "{why}");
        assert_eq!(out.findings[i].id, "verify.incomplete");
        assert!(row["checkpoint"].is_null());
    }
}

pub(super) fn single_test_reload(app: &Path, items: &str, build: crate::cli::AppBuilder) {
    let mode = CompileMode::Authored;
    std::fs::write(app.join("items.ts"), items).unwrap();
    let reload = r#"test "reload reuses bytecode with fresh state"
  clock settle
  expect text "status" == "Hill 1"
  reload
  clock settle
  expect text "status" == "Hill 1"
"#;
    std::fs::write(app.join("app.test.contract"), reload).unwrap();
    let tests = parse(app, reload, mode).unwrap();
    let uncached = crate::startup::SuitePlan::new(false, Some(build));
    let error = TestApp {
        suite: Some(&uncached),
        ..TestApp::new(app, &crate::built_carrier())
    }
    .run(&tests[0], mode, |_, _| Ok(()))
    .unwrap_err();
    assert!(error.contains("missing items.ts"), "{error}");

    std::fs::write(app.join("items.ts"), items).unwrap();
    let out = crate::cli::test_with_builder(&request(app, "app.test.contract"), build);
    assert_eq!(out.text, "1 tests, 0 failed", "{:?}", out.findings);
}

#[test]
fn seeded_launch_time_survives_reload_and_resolves_each_tests_zone_at_its_instant() {
    let out = run_inline(
        r#"type Clock = { epochAtZero: number, utcOffset: number, timeZone: string }
component App:
  resource wall = exactTime() as shape Clock
  view:
    text `${wall.epochAtZero} ${wall.utcOffset} ${wall.timeZone}` testId="clock"

test "winter":
  epoch "2026-12-06T15:00:00Z"
  time-zone "America/St_Johns"
  expect text "clock" == "1796569200000 -210 America/St_Johns"
  reload
  expect text "clock" == "1796569200000 -210 America/St_Johns"
test "summer":
  time-zone "America/St_Johns"
  epoch 1782864000000
  expect text "clock" == "1782864000000 -150 America/St_Johns"
test "default zone":
  epoch "2026-07-01"
  expect text "clock" == "1782864000000 0 UTC"
test "default instant":
  time-zone "Asia/Kolkata"
  expect text "clock" == "0 330 Asia/Kolkata"
test "unconfigured":
  expect text "clock" == "0 0 UTC"
"#,
    );
    assert_eq!(out.text, "5 tests, 0 failed", "{:?}", out.findings);
}

fn run_files(dir: &Dir, app: &str, tests: &str) -> exact_op::Outcome {
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    std::fs::write(dir.0.join("app.test.contract"), tests).unwrap();
    exact_test(&dir.0, "app.test.contract")
}

#[test]
fn seeded_collection_launch_checks_the_clock_and_refuses_stored_settings() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"app":{"id":"dev.exact.clock","name":"Clock"}}"#,
    )
    .unwrap();
    let out = run_files(
        &dir,
        r#"type Note = { id: string }
collection notes: Note key id origin:
  order (id)
type Clock = { epochAtZero: number, utcOffset: number, timeZone: string }
type Media = { prefersReducedMotion: bool }
component App:
  state draft = "" persist
  resource media = exactViewport() as shape Media
  resource wall = exactTime() as shape Clock
  view:
    column:
      text `${wall.epochAtZero} ${wall.utcOffset} ${wall.timeZone}` testId="clock"
      text (media.prefersReducedMotion ? "Still" : "Moving") testId="motion"
      list virtualized=true height=200 estimated-item-height=40:
        for note in notes:
          text note.id
"#,
        r#"test "unknown zone":
  time-zone "Invalid/City"
test "invalid date":
  epoch "2026-02-30"
test "fixed offset":
  epoch "1970-01-01T01:00:01+01:00"
  time-zone "Asia/Tokyo"
  prefer prefers-reduced-motion reduce
  expect text "motion" == "Still"
  prefer prefers-reduced-motion no-preference
  expect text "motion" == "Moving"
  expect text "clock" == "1000 540 Asia/Tokyo"
test "collection setting":
  stored draft "old note"
"#,
    );
    assert_eq!(out.text, "4 tests, 0 failed, 3 unknown");
    let rows = &out.result["tests"];
    for (i, reason) in [
        (0, "unknown time zone"),
        (1, "invalid test epoch"),
        (3, "stored draft is unsupported for collection"),
    ] {
        let error = rows[i]["unknown"].as_str().unwrap();
        assert!(error.contains(reason), "{error}");
    }
    assert!(rows[2]["checkpoint"].is_string());
}

#[test]
fn seeded_preferences_reach_the_first_view_and_follow_the_test_through_reload() {
    let dir = Dir::fresh().unwrap();
    let out = run_files(
        &dir,
        r#"type Media = { prefersReducedMotion: bool, prefersColorScheme: string, width: number, keyboardHeight: number }
type Page = { visibilityState: string, hasFocus: bool, persisted: bool, restores: number }
component App:
  resource media = exactViewport() as shape Media
  resource page = exactPage() as shape Page
  view:
    column:
      text `${media.prefersReducedMotion} ${media.prefersColorScheme} ${media.width} ${media.keyboardHeight}` testId="media"
      text `${page.visibilityState} ${page.hasFocus} ${page.persisted} ${page.restores}` testId="page"
      view width="1rem" testId="unit"
      AtLaunch(reduced=media.prefersReducedMotion)
component AtLaunch(reduced: bool):
  state initial = reduced
  view:
    text (initial ? "Still" : "Moving") testId="launch"
"#,
        r#"prefer prefers-color-scheme dark

test "motion and text size":
  prefer prefers-reduced-motion reduce
  prefer root-font-size "53px"
  size 320x500
  expect text "launch" == "Still"
  expect text "media" == "true dark 320 0"
  expect layout "unit" width == 53
  reload
  expect text "media" == "true dark 320 0"
  resize 480x600
  expect layout "unit" width == 53
  keyboard height 110
  prefer prefers-reduced-motion no-preference
  prefer root-font-size "24"
  expect text "launch" == "Still"
  expect text "media" == "false dark 480 110"
  expect layout "unit" width == 24
  reload
  expect text "launch" == "Moving"
  expect text "media" == "false dark 480 0"
  expect layout "unit" width == 24

test "hidden at launch":
  prefer visibility-state hidden
  prefer prefers-color-scheme light
  expect text "media" == "false light 390 0"
  expect layout "unit" width == 17
  expect text "page" == "hidden false false 0"
  prefer visibility-state visible
  expect text "page" == "visible true false 0"
  prefer visibility-state hidden
  reload
  expect text "page" == "hidden false false 0"

test "fresh page":
  expect text "page" == "visible true false 0"
test "invalid value":
  prefer prefers-reduced-motion sometimes
test "invalid unit":
  prefer root-font-size "12pxpx"
test "invalid font":
  prefer root-font-size "NaN"
test "unknown name":
  expect layout "unit" width == 17
  prefer unknown banana
"#,
    );
    assert_eq!(out.text, "7 tests, 4 failed", "{:?}", out.findings);
    let rows = failures(&out);
    for (row, word) in rows[3..]
        .iter()
        .zip(["sometimes", "12pxpx", "NaN", "unknown"])
    {
        assert!(row.1[0].contains(word), "{row:?}");
    }
    let launch = &out.findings[0];
    assert_eq!(launch.lost.as_deref(), Some("Nothing ran."));
    assert!(launch.actual.is_none());
    assert_eq!(out.findings[3].lost.as_deref(), Some("The test failed."));
}
