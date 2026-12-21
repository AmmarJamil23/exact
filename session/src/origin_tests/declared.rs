//! The shape's digest reads each field's declared type, not its lowered kind: a string
//! enum's members in order, an id's entity and carrier, else the scalar. A changed member,
//! an enum made a string, an id of another entity and an id made a string are each refused
//! at open with the rows kept; the unchanged declaration, a comment, an unrelated shape and
//! the shapes' file moved and `use`d from its new place open the rows.

use super::*;

const SHAPES: &str = r#"type Customer = {
  id: string,
}
type Order = {
  id: string,
}
type Note = {
  id: string,
  title: string,
  state: enum<"open", "closed">,
  owner: Id<Customer>,
}
"#;

const MAIN: &str = r#"use Note from "./shapes.contract"
collection notes: Note key id origin:
  order (id)
component Notes:
  state draft = ""
  action typeTitle(v: string):
    draft = v
  action add:
    write notes.add(Note(title=draft, state="open", owner=parseId<Customer>("c1")))
  view:
    column:
      input value=draft input=typeTitle aria-label="Title" testId="draft"
      button "Add note" press=add testId="add"
      if current(notes):
        text "Ready" testId="ready"
      list virtualized=true height=384 estimated-item-height=48 testId="notes":
        for n in notes:
          row height=48:
            text n.title
"#;

/// An edit: replacements in the shapes' file and in the app's, each matched exactly once,
/// and the place the shapes' file is written to.
type Edit = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);

const SHAPES_AT: &str = "shapes.contract";

const REFUSED: [Edit; 4] = [
    ("member", &[("\"closed\">", "\"done\">")], SHAPES_AT),
    (
        "enum to string",
        &[("state: enum<\"open\", \"closed\">", "state: string")],
        SHAPES_AT,
    ),
    (
        "entity",
        &[
            ("owner: Id<Customer>", "owner: Id<Order>"),
            ("parseId<Customer>", "parseId<Order>"),
        ],
        SHAPES_AT,
    ),
    (
        "id to string",
        &[
            ("owner: Id<Customer>", "owner: string"),
            ("parseId<Customer>(\"c1\")", "\"c1\""),
        ],
        SHAPES_AT,
    ),
];

const ADMITTED: [Edit; 4] = [
    ("unchanged", &[], SHAPES_AT),
    (
        "comment",
        &[(
            "type Note = {\n",
            "// The note a person keeps.\ntype Note = {\n",
        )],
        SHAPES_AT,
    ),
    (
        "unrelated",
        &[(
            "type Order = {\n",
            "type Other = {\n  x: number,\n}\ntype Order = {\n",
        )],
        SHAPES_AT,
    ),
    (
        "moved",
        &[("\"./shapes.contract\"", "\"./model/shapes.contract\"")],
        "model/shapes.contract",
    ),
];

/// The app directory with `edit` made: its two files under the fixture's manifest.
fn app_with((name, edits, at): &Edit) -> tempfile::TempDir {
    let (mut shapes, mut main) = (SHAPES.to_owned(), MAIN.to_owned());
    for (from, to) in edits.iter() {
        let found = shapes.matches(from).count() + main.matches(from).count();
        assert_eq!(found, 1, "{name}: {from:?} once in the sources");
        shapes = shapes.replacen(from, to, 1);
        main = main.replacen(from, to, 1);
    }
    let dir = shape::app_with(&main);
    let shapes_at = dir.path().join(at);
    std::fs::create_dir_all(shapes_at.parent().unwrap()).unwrap();
    std::fs::write(shapes_at, shapes).unwrap();
    dir
}

fn outcomes(edits: &[Edit]) -> (Vec<shape::Outcome>, Vec<String>) {
    let apps = edits.iter().map(|edit| (edit.0, app_with(edit)));
    let (outcomes, restored, _) = shape::outcomes(Counting, app_with(&ADMITTED[0]), apps);
    (outcomes, restored)
}

#[test]
fn a_changed_declared_type_is_refused_and_the_rows_kept() {
    let (outcomes, restored) = outcomes(&REFUSED);
    let opened: Vec<_> = (outcomes.iter())
        .filter(|(_, outcome)| {
            let refused = outcome.as_ref().err().map_or("", String::as_str);
            !refused.contains("written by another declaration of its shape")
        })
        .collect();
    assert!(opened.is_empty(), "opened: {opened:?}");
    assert_eq!(
        restored,
        ["kept"],
        "the rows, after every change was refused"
    );
}

#[test]
fn an_unchanged_declaration_opens_the_rows() {
    let (outcomes, _) = outcomes(&ADMITTED);
    for (name, outcome) in &outcomes {
        assert_eq!(outcome, &Ok(vec!["kept".to_owned()]), "{name}");
    }
}
