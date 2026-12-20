//! A control without a name, or `press` on a non-control, does not compile, and the
//! diagnostic names the fix (LLP 1172.024 V11). Each refused case is a seeded fault the
//! check must refuse; each accepted one, a name it must see.
use std::path::Path;

/// `body`, indented under a column in an app with a string, a flag and an action to bind.
fn app(body: &str) -> String {
    let body: String = body.lines().map(|l| format!("      {l}\n")).collect();
    format!("component App\n  state q = \"x\"\n  state on = false\n  action go\n    q = \"y\"\n  view\n    column\n{body}")
}

const REFUSED: &[(&str, &str)] = &[
    (
        "lower-control-unnamed",
        "button press=go\n  text \"Pause\" aria-hidden=true",
    ),
    (
        "lower-control-unnamed",
        "button press=go\n  row display=\"none\" aria-label=\"Pause\"\n    text \"II\"\n  image \"symbol:add\" alt=\"Add\" aria-hidden=\"true\"",
    ),
    (
        "lower-control-unnamed",
        "button press=go\n  row\n    view width=10 height=10 background-color=\"red\"",
    ),
    (
        "lower-control-image-unnamed",
        "button press=go\n  svg viewBox=\"0 0 10 10\" width=10 height=10\n    circle cx=5 cy=5 r=4",
    ),
    (
        "lower-control-image-unnamed",
        "button press=go\n  if on\n    image \"symbol:add\"",
    ),
    (
        "lower-control-unnamed",
        "button press=go width=20 height=20",
    ),
    ("lower-control-unnamed", "button press=go\n  text \"\""),
    (
        "lower-control-unnamed",
        "button press=go aria-label=\"\"\n  view width=20 height=20",
    ),
    ("lower-control-unnamed", "input value=q"),
    ("lower-control-unnamed", "input aria-label=\" \u{feff} \""),
    (
        "lower-control-unnamed",
        "input value=q placeholder=\"Search\"",
    ),
    ("lower-control-unnamed", "input type=\"email\" value=q"),
    ("lower-control-unnamed", "textarea value=q"),
    (
        "lower-control-unnamed",
        "select value=q\n  option \"One\" value=\"x\"",
    ),
    (
        "lower-control-unnamed",
        "input type=\"checkbox\" checked=on",
    ),
    (
        "lower-control-unnamed",
        "input type=\"radio\" name=\"g\" checked=on",
    ),
    ("lower-control-unnamed", "input type=\"range\" value=\"1\""),
    ("lower-control-unnamed", "input type=\"date\" value=q"),
    ("lower-control-unnamed", "input type=\"file\""),
    (
        "lower-control-unnamed",
        "select value=q aria-label=\"Size\"\n  option \"\" value=\"x\"",
    ),
    (
        "lower-control-unnamed",
        "link href=\"/\" width=20 height=20",
    ),
    (
        "lower-control-unnamed",
        "view role=\"tab\" width=20 height=20",
    ),
    (
        "lower-control-image-unnamed",
        "button press=go\n  image \"symbol:add\"",
    ),
    (
        "lower-control-image-unnamed",
        "button press=go\n  image \"symbol:add\" alt=\"\"",
    ),
    (
        "lower-press-not-control",
        "column press=go\n  text \"Open\"",
    ),
    ("lower-press-not-control", "text \"Open\" press=go"),
    ("lower-press-not-control", "input type=\"hidden\" press=go"),
    ("lower-press-not-control", "svg width=10 height=10 press=go"),
    (
        "lower-press-not-control",
        "svg width=10 height=10\n  g press=go\n    circle r=3",
    ),
    (
        "lower-press-not-control",
        "svg width=10 height=10\n  circle r=3 press=go",
    ),
];

const ACCEPTED: &[&str] = &[
    "button press=go\n  text \"II\" aria-hidden=true\n  text \"Pause\" aria-hidden=on",
    "button \"Save\" press=go",
    "button press=go\n  text \"Save\"",
    "button press=go\n  row\n    image \"symbol:add\"\n    text \"Add\"",
    "button press=go aria-label=\"Add\"\n  image \"symbol:add\"",
    "button press=go\n  image \"symbol:add\" alt=\"Add\"",
    "button press=go\n  text q",
    "button press=go aria-label=q width=20 height=20",
    "button press=go aria-hidden=true width=20 height=20",
    "text \"Email\" id=\"email\"\ninput value=q aria-labelledby=\"email\"",
    "input value=q aria-label=\"Search\"",
    "input aria-label=\"\u{feff}Search\"",
    "input type=\"hidden\" value=q",
    "textarea value=q aria-label=\"Notes\"",
    "select value=q aria-label=\"Size\"\n  option \"One\" value=\"x\"",
    "input type=\"checkbox\" checked=on aria-label=\"Done\"",
    "input type=\"range\" value=\"1\" aria-label=\"Volume\"",
    "input type=\"file\" aria-label=\"Attachment\"",
    "link href=\"/\"\n  text \"Home\"",
    "column role=\"button\" press=go\n  text \"Open\"",
    "button press=go aria-label=\"Draw\"\n  svg width=10 height=10\n    circle r=3 pointer-events=\"stroke\"",
];

#[test]
fn every_unnamed_control_is_refused_by_its_reason_and_every_name_is_seen() {
    let mut failures = Vec::new();
    for (id, body) in REFUSED {
        match contract::compile(&app(body)) {
            Err(e) if e.id == *id && !e.is_warning() => {
                assert!(
                    e.message.contains("aria-label") || e.message.contains("`button`"),
                    "{e}"
                );
            }
            other => failures.push(format!("expected {id} for {body:?}: {:?}", other.err())),
        }
    }
    for body in ACCEPTED {
        if let Err(e) = contract::compile(&app(body)) {
            failures.push(format!("expected {body:?} to compile: {e}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!((REFUSED.len(), ACCEPTED.len()), (30, 21));
}

#[test]
fn icon_buttons_read_the_last_image_label_with_or_without_merging() {
    for (merge, id) in [
        ("", "lower-control-image-unnamed"),
        (" a11y-merge=true", "lower-a11y-merge-empty"),
    ] {
        for (first, last) in [("alt", "aria-label"), ("aria-label", "alt")] {
            let button = format!("button press=go{merge}\n  image \"symbol:add\"");
            let blank = app(&format!("{button} {first}=\"Add\" {last}=\"\""));
            assert_eq!(contract::compile(&blank).unwrap_err().id, id);
            let named = app(&format!("{button} {first}=\"\" {last}=\"Add\""));
            contract::compile(&named).unwrap();
        }
    }
}

/// The bare form of each refusal is warned of nowhere: the refusal replaced the warning.
#[test]
fn no_warning_says_what_the_refusal_says() {
    let (result, warnings) = contract::compile_warned(&app("button press=go width=20 height=20"));
    assert_eq!(result.unwrap_err().id, "lower-control-unnamed");
    assert!(
        warnings.iter().all(|w| w.id != "lower-button-unlabelled"),
        "{warnings:?}"
    );
}

#[test]
fn each_catalogue_fixture_is_what_the_compiler_emits() {
    for id in [
        "lower-control-unnamed",
        "lower-control-image-unnamed",
        "lower-press-not-control",
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../diag/fixtures")
            .join(id);
        let source = std::fs::read_to_string(root.join("input/app.contract")).unwrap();
        let record: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("record.json")).unwrap())
                .unwrap();
        let error = contract::compile(&source).unwrap_err();
        assert_eq!(error.id, record["id"], "{id}");
        assert_eq!(error.message, record["message"], "{id}");
        assert_eq!(error.span.line, record["range"]["line"], "{id}");
        assert_eq!(error.span.col, record["range"]["column"], "{id}");
    }
}
