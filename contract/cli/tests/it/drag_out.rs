//! A drag out of the app (LLP 1094.000): `draggable` and `dataTransfer=`
//! lower to props the host holds before the gesture (D1, D3), and the runner
//! rewrites a commit's files and `url` to what the host carries, clearing a
//! prop left with nothing and journaling each refusal as the prop is
//! written (D2).

use crate::source::{boxed, Source};
use exact_kernel::{Kernel, PropId};
use exact_plan::Value;
use exact_runner::page::Platform;
use exact_runner::{DataError, DataSource, Event, Runner};
use std::path::Path;

struct Grants(&'static str);

impl DataSource for Grants {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn grants(&self) -> &str {
        self.0
    }
}

fn boot(platform: Platform, grants: &'static str) -> Runner<Source> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/drag-out.contract");
    boot_source(&std::fs::read_to_string(path).unwrap(), platform, grants)
}

fn boot_source(src: &str, platform: Platform, grants: &'static str) -> Runner<Source> {
    boot_on(src, platform, grants, Kernel::with_monospace())
}

/// A runner with no kernel, as a render on the server boots one (`host/render`).
fn boot_detached(platform: Platform, grants: &'static str) -> Runner<Source> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/drag-out.contract");
    boot_on(
        &std::fs::read_to_string(path).unwrap(),
        platform,
        grants,
        Kernel::detached(),
    )
}

fn boot_on(src: &str, platform: Platform, grants: &'static str, kernel: Kernel) -> Runner<Source> {
    let plan = contract::compile(src).unwrap();
    let plan = contract::bake(plan, boxed(Grants(grants))).unwrap();
    platform.boot(|| {
        Runner::boot(plan, boxed(Grants(grants)), kernel, Default::default(), "/").unwrap()
    })
}

fn view(r: &Runner<Source>, test_id: &str) -> u32 {
    let key = r.kernel().find_by_test_id(test_id)[0];
    r.kernel().node_by_key(key).unwrap().id
}

/// `(draggable, text, url, files)` of a node, as the host reads them.
fn drag(r: &Runner<Source>, test_id: &str) -> (Option<bool>, String, String, String) {
    let key = r.kernel().find_by_test_id(test_id)[0];
    let props = r.kernel().node_by_key(key).unwrap().props;
    let text = |p| props.str(p).unwrap_or_default().to_string();
    (
        props.bool(PropId::Draggable),
        text(PropId::DataTransferText),
        text(PropId::DataTransferUrl),
        text(PropId::DataTransferFiles),
    )
}

/// The prop a node holds, or none where the runner cleared it.
fn held(r: &Runner<Source>, test_id: &str, prop: PropId) -> Option<String> {
    let key = r.kernel().find_by_test_id(test_id)[0];
    let props = r.kernel().node_by_key(key).unwrap().props;
    props.str(prop).map(str::to_string)
}

/// The journal's drag refusals, without their clock stamps.
fn refusals(r: &Runner<Source>) -> Vec<String> {
    r.journal()
        .filter_map(|l| l.find("drag: refused").map(|at| l[at..].to_string()))
        .collect()
}

#[test]
fn each_argument_binds_its_prop_and_a_bound_draggable_follows_state() {
    let mut r = boot(Platform::Ios, "fs.read app:/data\n");
    let card = drag(&r, "card-1016");
    assert_eq!(
        card,
        (Some(true), "".into(), "".into(), "assets/1016.jpg".into())
    );
    assert_eq!(
        held(&r, "card-1016", PropId::DataTransferNames).as_deref(),
        Some("Mount Fuji.jpg"),
        "named by the card's title, the photo's suffix added (D14)"
    );
    let row = (
        "Mount Fuji".to_string(),
        "https://example.com/landmarks/1016".to_string(),
    );
    assert_eq!(
        drag(&r, "row"),
        (Some(true), row.0.clone(), row.1.clone(), "".into())
    );
    assert_eq!(drag(&r, "export").3, "app:/data/export.pdf");
    r.dispatch(view(&r, "edit"), Event::Press).unwrap();
    assert_eq!(drag(&r, "row"), (Some(false), row.0, row.1, "".into()));
    assert!(refusals(&r).is_empty(), "{:?}", refusals(&r));
    let plan = contract::compile(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/drag-out.contract"),
        )
        .unwrap(),
    )
    .unwrap();
    let still = contract::compile("component A\n  view\n    text \"a\"\n").unwrap();
    use exact_runner::uses::{uses, Capability};
    assert!(uses(&plan).has(Capability::DragOut) && !uses(&still).has(Capability::DragOut));
}

/// `DataTransfer(…)` has no value of its own (D1): a component that reads a prop in two of its arguments, a
/// collection's photos and their names, binds the prop within each argument, as each is its own binding, and
/// its drag carries both.
#[test]
fn a_component_reading_a_prop_in_two_arguments_drags_both() {
    let src = "component App\n  view\n    Pair(ids=[\"1016\", \"1017\"])\ncomponent Pair\n  props\n    ids: string[]\n  view\n    box testId=\"pair\" draggable=true dataTransfer=DataTransfer(files=ids.map((i) => `assets/${i}.jpg`), names=ids.map((i) => `Landmark ${i}`))\n      text \"Pair\"\n";
    let r = boot_source(src, Platform::Ios, "");
    assert_eq!(drag(&r, "pair").3, "assets/1016.jpg\nassets/1017.jpg");
    assert_eq!(
        held(&r, "pair", PropId::DataTransferNames).as_deref(),
        Some("Landmark 1016.jpg\nLandmark 1017.jpg")
    );
    assert!(refusals(&r).is_empty(), "{:?}", refusals(&r));
}

#[test]
fn the_runner_admits_files_by_the_grants_and_the_host_reach_and_journals_a_refusal_as_it_writes_the_prop(
) {
    // No grant covers the export: refused on every host, the shipped file kept, the emptied prop cleared.
    let mut r = boot(Platform::Macos, "");
    assert_eq!(held(&r, "export", PropId::DataTransferFiles), None);
    assert_eq!(drag(&r, "card-1016").3, "assets/1016.jpg");
    assert_eq!(
        refusals(&r),
        ["drag: refused: app:/data/export.pdf is outside the app's fs.read grants"]
    );
    // A commit that leaves the export's files alone journals nothing again.
    r.dispatch(view(&r, "edit"), Event::Press).unwrap();
    assert_eq!(refusals(&r).len(), 1);
    // The browser cannot read an `app:/` file inside `dragstart`, granted or not.
    let web = boot(Platform::Web, "fs.read app:/data\n");
    assert_eq!(drag(&web, "export").3, "");
    assert_eq!(
        refusals(&web),
        ["drag: refused: app:/data/export.pdf: an app:/ file cannot be dragged on the web"]
    );
    // A render with no kernel builds no prop op, so nothing journals the refusal, and its document carries what a commit admits.
    let mut detached = boot_detached(Platform::Web, "fs.read app:/data\n");
    let doc = detached.document_tree().unwrap();
    let export = doc
        .nodes()
        .iter()
        .find(|n| n.props.str(PropId::TestId) == Some("export"))
        .unwrap();
    assert_eq!(export.props.str(PropId::DataTransferFiles), None);
    assert_eq!(export.props.str(PropId::DataTransferText), Some("Export"));
    assert!(refusals(&detached).is_empty());
    // A host with no drag admits what the rule admits, so `tree` shows the declaration.
    let linux = boot(Platform::Linux, "fs.read app:/data\n");
    assert_eq!(drag(&linux, "export").3, "app:/data/export.pdf");
}

#[test]
fn bound_entries_and_urls_are_refused_by_the_same_rules() {
    // A template of literals is a constant the compiler folds, admitted as a bound value is.
    let src = "component A\n  state files = [\"assets/a.jpg\", \"img/x.jpg\", \"app:/data/../x.pdf\"]\n  state link = \"/card/1\"\n  view\n    column\n      column draggable=true dataTransfer=DataTransfer(files=files, url=link) testId=\"odd\"\n        text \"a\"\n      column draggable=true dataTransfer=DataTransfer(url=`https://${\"example.com\"}/a b`) testId=\"folded\"\n        text \"b\"\n";
    let mut r = boot_source(src, Platform::Ios, "fs.read app:/data\n");
    // A render with no kernel folds the same admitted files and URL into its document.
    let (odd, folded) = (view(&r, "odd"), view(&r, "folded"));
    let doc = r.document_tree().unwrap();
    let odd = &doc.node(odd).unwrap().props;
    assert_eq!(odd.str(PropId::DataTransferFiles), Some("assets/a.jpg"));
    assert_eq!(odd.str(PropId::DataTransferUrl), None);
    assert_eq!(
        doc.node(folded).unwrap().props.str(PropId::DataTransferUrl),
        None
    );
    assert_eq!(
        held(&r, "odd", PropId::DataTransferFiles).as_deref(),
        Some("assets/a.jpg")
    );
    assert_eq!(held(&r, "odd", PropId::DataTransferUrl), None);
    assert_eq!(held(&r, "folded", PropId::DataTransferUrl), None);
    assert_eq!(
        refusals(&r),
        [
            "drag: refused: img/x.jpg is neither a shipped assets/ file nor an app:/ path",
            "drag: refused: app:/data/../x.pdf is not a plain app:/ path",
            "drag: refused: url is not an absolute http: or https: URL: another app cannot open this app's path",
            "drag: refused: url is not an absolute http: or https: URL: it holds a space, a tab, a line break or another control character; write a space as `%20` and remove the rest",
        ]
    );
}

#[test]
fn each_refusal_names_what_to_write_instead() {
    let node = |attrs: &str| {
        format!("component A\n  state n = 0\n  state dx = 0\n  action go\n    n = 1\n  action moved(x: number, y: number)\n    dx = x\n  view\n    column {attrs}\n      text \"a\"\n")
    };
    let refused = |src: &str| contract::compile(src).err().map(|e| (e.id, e.message));
    for (attrs, id, says) in [
        (
            "draggable=true dataTransfer=DataTransfer(title=\"a\")",
            "type-data-transfer",
            "has no argument `title`",
        ),
        (
            "draggable=true dataTransfer=DataTransfer()",
            "type-data-transfer",
            "needs `text=`, `url=`, `files=`, or `type=` and `data=`",
        ),
        (
            "draggable=true dataTransfer=DataTransfer(files=[])",
            "type-data-transfer",
            "`files=[]` carries nothing",
        ),
        (
            "draggable=true dataTransfer=DataTransfer(url=\"/card/1\")",
            "type-data-transfer",
            "another app cannot open this app's path",
        ),
        (
            "draggable=true dataTransfer=DataTransfer(url=\"https://:443/\")",
            "type-data-transfer",
            "it names no host; write the host after `https://`",
        ),
        (
            "draggable=true dataTransfer=DataTransfer(files=[\"https://example.com/a.jpg\"])",
            "type-data-transfer",
            "a remote image's address goes in `url=`",
        ),
        (
            "draggable=true dataTransfer=\"a\"",
            "type-data-transfer",
            "`dataTransfer` takes",
        ),
        (
            "draggable=true dataTransfer=DataTransfer(files=[(true ? \"assets/a.jpg\" : \"#b\")])",
            "type-data-transfer",
            "a picture of an element is `share`'s",
        ),
        (
            "draggable=true dataTransfer=DataTransfer(text=\"a\") drag=go",
            "lower-handler-later",
            "Exact does not expose a drag's continuous motion at its source",
        ),
        (
            "dragend=go",
            "lower-drag-event-source",
            "`dragend` is heard where a drag begins, on a node that declares `draggable`",
        ),
        (
            "draggable=false dragstart=go",
            "lower-drag-event-source",
            "has `draggable=false`, so it never drags",
        ),
    ] {
        let (got, message) = refused(&node(attrs)).unwrap_or_default();
        assert!(
            got == id && message.contains(says),
            "{attrs}: {got} {message}"
        );
    }
    let input =
        "component A\n  view\n    input draggable=true dataTransfer=DataTransfer(text=\"a\")\n";
    let (id, message) = refused(input).unwrap();
    assert_eq!(id, "lower-attr-tag");
    assert!(
        message.contains("a text field drags its own selected text"),
        "{message}"
    );
    assert!(refused(&node("draggable=false")).is_none());
    // LLP 1094.000 D16: a drag's start and end are heard where it begins, by a literal or a bound `draggable`
    for attrs in [
        "draggable=true dataTransfer=DataTransfer(text=\"a\") dragstart=go dragend=go",
        "draggable=(n == 0) dataTransfer=DataTransfer(text=\"a\") dragstart=go",
    ] {
        assert!(refused(&node(attrs)).is_none(), "{attrs}");
    }
    let field = "component A\n  state n = 0\n  action go\n    n = 1\n  view\n    input draggable=true dataTransfer=DataTransfer(text=\"a\") dragstart=go\n";
    assert_eq!(
        refused(field).unwrap_or_default().0,
        "lower-attr-tag",
        "an ineligible tag is refused as before"
    );
    // `draggable=false` drags nothing, so a gesture beside it claims nothing.
    assert!(refused(&node("draggable=false pan=moved")).is_none());
    let within = |body: &str| format!("component A\n  view\n    {body}\n");
    for (body, id, says) in [
        ("scroll draggable=true dataTransfer=DataTransfer(text=\"a\")\n      text \"a\"", "lower-attr-tag", "a scroller's drags scroll it"),
        ("text\n      text \"a\"\n      image \"assets/a.png\" draggable=true dataTransfer=DataTransfer(text=\"a\")", "lower-attr-tag", "a run of text is part of its paragraph"),
        ("list appearance=\"auto\"\n      section\n        header\n          link href=\"/a\" draggable=true dataTransfer=DataTransfer(text=\"a\")\n            text \"a\"\n        column\n          text \"r\"", "lower-draggable-grouped", "nothing inside them drags out"),
    ] {
        let (got, message) = refused(&within(body)).unwrap_or_default();
        assert!(got == id && message.contains(says), "{body}: {got} {message}");
    }
    // A component is inlined before a grouped list's sections are read: the first component is the root.
    let component = "component A\n  view\n    list appearance=\"auto\"\n      section\n        column\n          Row()\ncomponent Row\n  view\n    link href=\"/a\" draggable=true dataTransfer=DataTransfer(text=\"a\")\n      text \"a\"\n";
    assert_eq!(
        refused(component).unwrap_or_default().0,
        "lower-draggable-grouped"
    );
    assert!(refused(&within("list appearance=\"auto\"\n      section\n        column\n          link href=\"/a\" draggable=false\n            text \"a\"")).is_none());
    // A literal shipped file the app does not ship, checked against its assets.
    let dir = std::env::temp_dir().join(format!("exact-contract-drag-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/here.jpg"), b"x").unwrap();
    let files = "draggable=true dataTransfer=DataTransfer(files=[\"assets/here.jpg\", \"assets/gone.jpg\"])";
    std::fs::write(dir.join("app.contract"), node(files)).unwrap();
    let e = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    assert_eq!((e.id.as_str(), e.message.as_str()), ("lower-draggable-unreadable", "`assets/gone.jpg` is not a file this app ships. Name a file under `assets/`, as an `image` would"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// LLP 1077 D20: a lift's outline is `auto` or a clip path's shape, and nothing shapes a lift where the
/// platform's cell or a paragraph's lines lift instead (LLP 1094.000 D4).
#[test]
fn a_lift_shape_is_refused_by_name_and_where_nothing_lifts_by_it() {
    let refused = |src: &str| contract::compile(src).err().map(|e| (e.id, e.message));
    let within = |body: &str| format!("component A\n  view\n    {body}\n");
    let shaped = "column -exact-lift-shape=\"inset(-12px round 20px)\" -exact-lift-background=\"transparent\" draggable=true dataTransfer=DataTransfer(text=\"a\")\n      text \"a\"";
    assert!(refused(&within(shaped)).is_none());
    for (value, says) in [
        ("none", "a lift always has an outline"),
        ("url(#clip)", "names an SVG clip path"),
        (
            "square",
            "expected auto, painted, or one of `clip-path`'s shapes",
        ),
    ] {
        let (got, message) = refused(&within(&format!(
            "column -exact-lift-shape=\"{value}\"\n      text \"a\""
        )))
        .unwrap_or_default();
        assert!(message.contains(says), "{value}: {got} {message}");
    }
    let section = |row: &str| {
        format!("list appearance=\"auto\"\n      section\n        column\n          {row}\n            text \"r\"")
    };
    for body in [
        section("column -exact-lift-shape=\"inset(-8px)\""),
        section("column -exact-lift-background=\"red\""),
    ] {
        assert_eq!(
            refused(&within(&body)).unwrap_or_default().0,
            "lower-lift-grouped",
            "{body}"
        );
    }
    let classed = format!(
        "style Lifted\n  -exact-lift-shape=\"inset(-8px round 12px)\"\n\n{}",
        within(&section("column class=Lifted"))
    );
    let (got, message) = refused(&classed).unwrap_or_default();
    assert!(
        got == "lower-lift-grouped" && message.contains("the platform's own cells"),
        "a class that sets it is refused too: {got} {message}"
    );
    let run = within("text\n      text \"a\"\n      text \"b\" -exact-lift-shape=\"inset(-4px)\"");
    let (got, message) = refused(&run).unwrap_or_default();
    assert!(
        got == "lower-attr-tag" && message.contains("a run lifts by its lines"),
        "{got} {message}"
    );
}

#[test]
fn expect_drag_reads_each_form_and_names_them_when_it_cannot() {
    let src = "test \"drag\"\n  expect drag \"card\" has \"image/jpeg\" name \"1016-thumb.jpg\"\n  expect drag \"row\" has \"text/plain\" == \"Mount Fuji\"\n  expect drag \"card\" missing \"text/plain\"\n  expect drag \"off\" none\n";
    let json = contract::tests_json(&contract::tests(src).unwrap());
    for want in [
        r#"{"op":"expect-drag","target":"card","present":true,"kind":"image/jpeg","name":"1016-thumb.jpg","line":2}"#,
        r#"{"op":"expect-drag","target":"row","present":true,"kind":"text/plain","value":"Mount Fuji","line":3}"#,
        r#"{"op":"expect-drag","target":"card","present":false,"kind":"text/plain","line":4}"#,
        r#"{"op":"expect-drag","target":"off","present":false,"line":5}"#,
    ] {
        assert!(json.contains(want), "{want}\n{json}");
    }
    for (bad, id) in [
        ("\"card\"", "syntax-expected-step"),
        ("\"card\" carries \"text/plain\"", "syntax-expected-step"),
        ("card none", "syntax-expected-string"),
    ] {
        let error = contract::tests(&format!("test \"drag\"\n  expect drag {bad}\n")).unwrap_err();
        assert_eq!(error.id, id, "{bad}");
    }
    // `missing` takes no value: what follows is not a step.
    assert!(contract::tests(
        "test \"drag\"\n  expect drag \"card\" missing \"text/plain\" == \"a\"\n"
    )
    .is_err());
}

#[test]
fn scroll_into_view_commits_admit_drag_data_on_action_and_materialized_rows() {
    let src = r#"component App
  state badUrl = "https://example.com/ok"
  state badFiles = ["assets/ok.jpg"]
  state items = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35]
  action poisonAndSeek
    badUrl = "javascript:alert(1)"
    badFiles = ["Info.plist", "app:/data/secret/key.txt"]
    scrollIntoView("feed", 30, block="start")
  view
    column height=400 width=300
      column draggable=true dataTransfer=DataTransfer(url=badUrl, files=badFiles) testId="outside"
        text "outside"
      list id="feed" virtualized=true height=200 width=300 estimated-item-height=50 testId="feed"
        for i in items key=i
          column height=50 draggable=true dataTransfer=DataTransfer(url=(i >= 30 ? "file:///etc/passwd" : "https://example.com/ok"), files=(i >= 30 ? ["Info.plist", "assets/ok.jpg"] : ["assets/ok.jpg"])) testId=`row-${i}`
            text `${i}`
"#;
    let mut r = boot_source(src, Platform::Macos, "");
    assert_eq!(
        held(&r, "outside", PropId::DataTransferUrl).as_deref(),
        Some("https://example.com/ok")
    );
    r.act("poisonAndSeek", vec![]).unwrap();
    assert_eq!(held(&r, "outside", PropId::DataTransferUrl), None);
    assert_eq!(held(&r, "outside", PropId::DataTransferFiles), None);
    assert_eq!(held(&r, "row-30", PropId::DataTransferUrl), None);
    assert_eq!(
        held(&r, "row-30", PropId::DataTransferFiles).as_deref(),
        Some("assets/ok.jpg")
    );
    let logged = refusals(&r);
    assert!(
        logged.iter().any(|l| l.contains("Info.plist")),
        "{logged:?}"
    );
    assert!(
        logged
            .iter()
            .any(|l| l.contains("app:/data/secret/key.txt is outside the app's fs.read grants")),
        "{logged:?}"
    );
    assert!(
        logged
            .iter()
            .any(|l| l.contains("not an absolute http: or https: URL")),
        "{logged:?}"
    );

    // Direct scroll_into_view_at materializing row 35 also admits drag props.
    let feed = view(&r, "feed");
    r.scroll_into_view_at(feed, "35", "start", "nearest")
        .unwrap();
    assert_eq!(held(&r, "row-35", PropId::DataTransferUrl), None);
    assert_eq!(
        held(&r, "row-35", PropId::DataTransferFiles).as_deref(),
        Some("assets/ok.jpg")
    );
}

#[test]
fn drop_acceptance_and_springload_compile_time_refusals() {
    let refused = |src: &str| contract::compile(src).err().map(|e| (e.id, e.message));
    let col = |attrs: &str| {
        format!(
            "component A\n  state ids = [\"1001\"]\n  state ok = false\n  action dropped(e: DragEvent)\n    ok = e.items.length > 0\n  view\n    column {attrs}\n      text \"a\"\n"
        )
    };
    let oversized = "x".repeat(exact_plan::drag_accept::MAX_CUSTOM_DATA_BYTES + 1);
    for (src, id, says) in [
        (
            col("draggable=true dataTransfer=DataTransfer(type=\"x-exact/landmark\")"),
            "type-data-transfer",
            "`type=` and `data=` go together",
        ),
        (
            col("draggable=true dataTransfer=DataTransfer(data=\"1001\")"),
            "type-data-transfer",
            "`type=` and `data=` go together",
        ),
        (
            col("draggable=true dataTransfer=DataTransfer(type=\"text/plain\", data=\"hi\")"),
            "type-data-transfer",
            "`type=` names a custom type `x-exact/<name>`",
        ),
        (
            col("draggable=true dataTransfer=DataTransfer(type=\"x-exact/BAD\", data=\"1\")"),
            "type-data-transfer",
            "`type=` names a custom type `x-exact/<name>`",
        ),
        (
            col(&format!(
                "draggable=true dataTransfer=DataTransfer(type=\"x-exact/a\", data=\"{oversized}\")"
            )),
            "type-data-transfer",
            "`data=` holds at most 64 KiB",
        ),
        (
            col("dropAccept=\"image/*\""),
            "lower-drop-accept",
            "add `drop=` or remove `dropAccept`",
        ),
        (
            col("draggable=false dropAccept=\"image/*\""),
            "lower-drop-accept",
            "add `drop=` or remove `dropAccept`",
        ),
        (
            col("drop=dropped dropAccept=\"\""),
            "lower-drop-accept",
            "write `dropAccept=\"none\"`",
        ),
        (
            col("drop=dropped dropAccept=\"   \""),
            "lower-drop-accept",
            "write `dropAccept=\"none\"`",
        ),
        (
            col("drop=dropped dropAccept=\"none, image/*\""),
            "lower-drop-accept",
            "`dropAccept` takes `none` alone",
        ),
        (
            col("drop=dropped dropAccept=\"bogus/type\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\".\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\"csv\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\"*.csv\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\".csv.\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\".c sv\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\".é\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\".1234567890123456\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("drop=dropped dropAccept=\"none,.csv\""),
            "lower-drop-accept",
            "file endings (`.csv`)",
        ),
        (
            col("dropReject=ids"),
            "lower-drop-reject",
            "declare `drop=` and a `dropAccept=` containing an `x-exact/*` type",
        ),
        (
            col("drop=dropped dropReject=ids"),
            "lower-drop-reject",
            "declare `drop=` and a `dropAccept=` containing an `x-exact/*` type",
        ),
        (
            col("drop=dropped dropAccept=\"image/*\" dropReject=ids"),
            "lower-drop-reject",
            "declare `drop=` and a `dropAccept=` containing an `x-exact/*` type",
        ),
        (
            col("springload=true"),
            "lower-attr-tag",
            "`springload` belongs to a `link`, a `button`, or a `tab`",
        ),
        (
            col("draggable=false springload=true"),
            "lower-attr-tag",
            "`springload` belongs to a `link`, a `button`, or a `tab`",
        ),
        (
            "component A\n  state ok = false\n  action dropped(e: DragEvent)\n    ok = true\n  view\n    button role=\"tab\" drop=dropped springload=true\n      text \"Collections\"\n"
                .to_string(),
            "lower-springload-tab-drop",
            "a native `tab` cannot combine `springload` with `drop`",
        ),
        (
            "component A\n  state r = \"tab\"\n  state ok = false\n  action dropped(e: DragEvent)\n    ok = true\n  view\n    button role=r drop=dropped springload=true\n      text \"Dynamic\"\n"
                .to_string(),
            "lower-springload-tab-drop",
            "a native `tab` cannot combine `springload` with `drop`",
        ),
        (
            "component A\n  state ok = false\n  action dropped(e: DragEvent)\n    ok = true\n  view\n    button role=\"TAB\" drop=dropped springload=true\n      text \"Upper\"\n"
                .to_string(),
            "lower-springload-tab-drop",
            "a native `tab` cannot combine `springload` with `drop`",
        ),
    ] {
        let (got, msg) = refused(&src).unwrap_or_default();
        assert!(got == id && msg.contains(says), "{src}\ngot: {got} {msg}");
    }

    // Valid forms compile cleanly: custom-only with empty data, dropAccept + dropReject,
    // file endings, bound dropAccept + dropReject, springload on link/button/tab.
    for ok_src in [
        col("draggable=true dataTransfer=DataTransfer(type=\"x-exact/tag\", data=\"\")"),
        col("drop=dropped dropAccept=\"x-exact/landmark, image/*, haptics/ivs\" dropReject=ids"),
        col("drop=dropped dropAccept=\"text/csv,.csv\""),
        col("drop=dropped dropAccept=\".tar.gz, .123456789012345\""),
        "component App\n  state taken = 0\n  action took(e: DragEvent)\n    taken = e.files.length\n  view\n    main\n      view drop=took dropAccept=\"text/csv,.csv\" width=\"12rem\" height=\"6rem\"\n        text \"Drop a CSV\"\n      text `${taken}`\n"
            .to_string(),
        "component A\n  state acc = \"x-exact/a\"\n  state ids = [\"1\"]\n  action dropped(e: DragEvent)\n    acc = e.types.join(\",\")\n  view\n    column drop=dropped dropAccept=acc dropReject=ids\n      link href=\"/a\" springload=true\n        text \"Go\"\n      button springload=true\n        text \"Open\"\n      column role=\"tab\" springload=true\n        text \"Tab\"\n"
            .to_string(),
    ] {
        contract::compile(&ok_src).unwrap_or_else(|e| panic!("{ok_src}\nfailed: {e}"));
    }
    assert!(
        contract_lower::vocab::accepts(exact_kernel::PropId::DropAccept)
            .unwrap()
            .contains("file endings (`.csv`"),
        "contract vocab dropAccept names file endings"
    );
}

#[test]
fn custom_drag_pair_retains_raw_values_and_recovers_atomically() {
    let src = r#"component App
  state ty = "x-exact/BAD"
  state val = "1001"
  state show = true
  action fixType
    ty = "x-exact/landmark"
  action setVal(next: string)
    val = next
  action remount
    show = !show
  view
    column
      button "fix" testId="fix" press=fixType
      button "remount" testId="remount" press=remount
      if show
        column testId="card" draggable=true dataTransfer=DataTransfer(type=ty, data=val)
          text "card"
"#;
    let mut r = boot_source(src, Platform::Ios, "");
    // Initial invalid type clears both admitted props and journals once.
    assert_eq!(held(&r, "card", PropId::DataTransferType), None);
    assert_eq!(held(&r, "card", PropId::DataTransferData), None);
    assert_eq!(refusals(&r).len(), 1);

    // Changing ONLY `ty` to valid restores both admitted props using retained `val`.
    r.dispatch(view(&r, "fix"), Event::Press).unwrap();
    assert_eq!(
        held(&r, "card", PropId::DataTransferType).as_deref(),
        Some("x-exact/landmark")
    );
    assert_eq!(
        held(&r, "card", PropId::DataTransferData).as_deref(),
        Some("1001")
    );

    // Oversized `val` (> 64 KiB) clears both admitted props and journals once.
    r.act(
        "setVal",
        vec![Value::str(
            &"x".repeat(exact_plan::drag_accept::MAX_CUSTOM_DATA_BYTES + 1),
        )],
    )
    .unwrap();
    assert_eq!(held(&r, "card", PropId::DataTransferType), None);
    assert_eq!(held(&r, "card", PropId::DataTransferData), None);
    assert_eq!(refusals(&r).len(), 2);

    // Changing ONLY `val` to "" restores both admitted props with `DataTransferData == Some("")`.
    r.act("setVal", vec![Value::str("")]).unwrap();
    assert_eq!(
        held(&r, "card", PropId::DataTransferType).as_deref(),
        Some("x-exact/landmark")
    );
    assert_eq!(
        held(&r, "card", PropId::DataTransferData).as_deref(),
        Some("")
    );

    // Unmount and remount clears stale retained raw pair cleanly.
    r.dispatch(view(&r, "remount"), Event::Press).unwrap();
    r.dispatch(view(&r, "remount"), Event::Press).unwrap();
    assert_eq!(
        held(&r, "card", PropId::DataTransferType).as_deref(),
        Some("x-exact/landmark")
    );
    assert_eq!(
        held(&r, "card", PropId::DataTransferData).as_deref(),
        Some("")
    );
}

#[test]
fn custom_drag_pair_refreshes_on_virtualized_row_renewal() {
    use exact_runner::CollectionFeedback;
    let src = r#"shape RowItem
  id: number
  ty: string
  val: string
component App
  state items = [
    RowItem(id=0, ty="x-exact/BAD", val="same"),
    RowItem(id=1, ty="x-exact/BAD", val="same"),
    RowItem(id=2, ty="x-exact/BAD", val="same"),
    RowItem(id=3, ty="x-exact/BAD", val="same"),
    RowItem(id=4, ty="x-exact/BAD", val="same"),
    RowItem(id=5, ty="x-exact/BAD", val="same"),
    RowItem(id=6, ty="x-exact/BAD", val="same"),
    RowItem(id=7, ty="x-exact/BAD", val="same"),
    RowItem(id=8, ty="x-exact/BAD", val="same"),
    RowItem(id=9, ty="x-exact/BAD", val="same"),
    RowItem(id=10, ty="x-exact/BAD", val="same"),
    RowItem(id=11, ty="x-exact/BAD", val="same"),
    RowItem(id=12, ty="x-exact/landmark", val="same"),
    RowItem(id=13, ty="x-exact/landmark", val="same"),
    RowItem(id=14, ty="x-exact/landmark", val="same"),
    RowItem(id=15, ty="x-exact/landmark", val="same"),
    RowItem(id=16, ty="x-exact/landmark", val="same"),
    RowItem(id=17, ty="x-exact/landmark", val="same"),
    RowItem(id=18, ty="x-exact/landmark", val="same"),
    RowItem(id=19, ty="x-exact/landmark", val="same"),
    RowItem(id=20, ty="x-exact/BAD", val="same"),
    RowItem(id=21, ty="x-exact/BAD", val="same"),
    RowItem(id=22, ty="x-exact/BAD", val="same"),
    RowItem(id=23, ty="x-exact/BAD", val="same"),
    RowItem(id=24, ty="x-exact/BAD", val="same"),
    RowItem(id=25, ty="x-exact/BAD", val="same"),
    RowItem(id=26, ty="x-exact/BAD", val="same"),
    RowItem(id=27, ty="x-exact/BAD", val="same"),
    RowItem(id=28, ty="x-exact/BAD", val="same"),
    RowItem(id=29, ty="x-exact/BAD", val="same")
  ]
  view
    list virtualized=true height=160 estimated-item-height=40 testId="list"
      for it in items key=it.id
        column testId=`row-${it.id}` height=40 draggable=true dataTransfer=DataTransfer(type=it.ty, data=it.val)
          text it.val
"#;
    let mut r = boot_source(src, Platform::Ios, "");
    r.set_row_reuse(true);
    let scroll_to = |r: &mut Runner<Source>, offset: f64| {
        let c = &r.collections()[0];
        let fb = CollectionFeedback {
            view: c.view,
            revision: c.revision,
            scroll_sequence: c.scroll_sequence + 1,
            offset,
            port_cross: 400.,
            port_main: 160.,
            cross: 400.,
            padding: [0.0; 2],
            measurements: vec![],
            focus_view: None,
            interaction_view: None,
        };
        let res = r.collection_feedback(fb).unwrap();
        assert!(res.error.is_none(), "{:?}", res.error);
        r.last_instance_work().rows_rebound
    };
    let _ = scroll_to(&mut r, 0.0);
    // Scroll into rows 12..19 where `val` is unchanged ("same") but `ty` becomes valid.
    let rebound1 = scroll_to(&mut r, 600.0);
    assert!(rebound1 > 0, "expected virtualized row reuse to renew rows");
    assert_eq!(
        held(&r, "row-15", PropId::DataTransferType).as_deref(),
        Some("x-exact/landmark")
    );
    assert_eq!(
        held(&r, "row-15", PropId::DataTransferData).as_deref(),
        Some("same")
    );
    // Scroll into rows 20..29 where `ty` becomes invalid again, then further so an
    // invalid row reuses an already-invalid row with identical raw values and still
    // journals a fresh refusal for the new incarnation.
    let before = refusals(&r).len();
    let rebound2 = scroll_to(&mut r, 1000.0);
    assert!(rebound2 > 0);
    assert_eq!(held(&r, "row-25", PropId::DataTransferType), None);
    assert_eq!(held(&r, "row-25", PropId::DataTransferData), None);
    assert!(
        refusals(&r).len() > before,
        "renewed invalid rows must journal fresh refusals"
    );
}

#[test]
fn springload_role_uses_first_recognized_concrete_aria_role() {
    // First recognized role is `heading`, not `tab` -> `column` cannot declare `springload`.
    let bad_col = r#"component App
  view
    column role="heading tab" springload=true
      text "Not a tab"
"#;
    assert_eq!(contract::compile(bad_col).unwrap_err().id, "lower-attr-tag");

    // First recognized role is `button`, not `tab` -> `button` CAN combine `springload` with `drop`.
    let ok_btn = r#"component App
  state seen = 0
  action took(e: DragEvent)
    seen = e.types.length
  view
    button "Folder" role="button tab" springload=true drop=took
"#;
    assert!(contract::compile(ok_btn).is_ok());

    // Unknown fallback token before `tab` resolves effective role to `tab` (WAI-ARIA 1.3 §5.4).
    let ok_fallback_tab = r#"component App
  view
    column role="unknown tab" springload=true
      text "Fallback tab"
"#;
    assert!(contract::compile(ok_fallback_tab).is_ok());

    let bad_fallback_tab_drop = r#"component App
  state seen = 0
  action took(e: DragEvent)
    seen = e.types.length
  view
    button "Tab" role="unknown tab" springload=true drop=took
"#;
    assert_eq!(
        contract::compile(bad_fallback_tab_drop).unwrap_err().id,
        "lower-springload-tab-drop"
    );
}

#[test]
fn a_first_batch_matches_each_link_to_its_drag_data() {
    let src = r#"component App
  view
    column
      for i in range(275) key=i
        link href="https://example.org" testId=`link-${i}` draggable=true dataTransfer=DataTransfer(type="x-exact/item", text=`Item ${i}`, html=`<strong>${i}</strong>`, data=`${i}`)
          text `Item ${i}`
"#;
    let r = boot_source(src, Platform::Ios, "");
    for i in [0, 137, 274] {
        let id = format!("link-{i}");
        let prop = |p| held(&r, &id, p);
        assert_eq!(prop(PropId::DataTransferText), Some(format!("Item {i}")));
        assert_eq!(
            prop(PropId::DataTransferHtml),
            Some(format!("<div><b>{i}</b></div>"))
        );
        assert_eq!(prop(PropId::DataTransferMarkup), None);
        assert_eq!(
            prop(PropId::DataTransferType).as_deref(),
            Some("x-exact/item")
        );
        assert_eq!(prop(PropId::DataTransferData), Some(i.to_string()));
    }
}
