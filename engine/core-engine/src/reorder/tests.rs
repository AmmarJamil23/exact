use super::*;
use exact_engine_api::{Engine, Viewport};
use exact_scene::NativeEvent;

fn host() -> HostInputs {
    crate::failure_tests::test_host(Viewport {
        width: 390.0,
        height: 600.0,
        font: 16.0,
    })
}

#[test]
fn reorder_drop_validates_payload_single_and_cross_list_in_core_engine() {
    let src = r#"component App
  state left = ["a", "b", "c"]
  state right = ["d"]
  state log = ""
  action onDrop(item: string, before: option<string>, ev: ReorderEvent)
    let b = match before { case some(v) => v, case none => "end" }
    log = `${item}->${b}:${ev.from}->${ev.to}`
  view
    column
      list id="left" testId="left" virtualized=true reorderGroup="board" reorderdrop=onDrop estimated-item-height=40 height=200
        for row in left key=row
          column height=40
            box reorderFor="left" width=24 height=24
            text row
      list id="right" testId="right" virtualized=true reorderGroup="board" reorderdrop=onDrop estimated-item-height=40 height=200
        for row in right key=row
          column height=40
            box reorderFor="right" width=24 height=24
            text row
      text log testId="log"
"#;
    let plan = alloc::rc::Rc::new(contract::compile(src).expect("compile"));
    let mut engine = CoreEngine::new(&plan, 1, host()).expect("core engine");
    assert!(engine.open("/").is_ok());
    let rev = engine
        .take_revision()
        .expect("take_revision")
        .expect("first rev");
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            1,
            rev.header.revision,
            rev.header.generation,
        )),
        Verdict::Accepted
    );
    // Verify Table::Reorder rows were projected for both lists, rows, and handles.
    assert!(rev.reorders.iter().any(|r| r.role == 0 && r.index == 3));
    assert!(rev.reorders.iter().any(|r| r.role == 0 && r.index == 1));
    assert!(rev.reorders.iter().any(|r| r.role == 1));
    assert!(rev.reorders.iter().any(|r| r.role == 2));

    let mut snap = exact_scene::Snapshot::default();
    snap.apply(&rev).unwrap();
    let find = |e: &CoreEngine, s: &exact_scene::Snapshot, tid: &str| {
        let mut found = None;
        e.test_identifiers(None, |_, id, name| {
            if name == tid {
                found = Some(id);
            }
        });
        let id = found.expect(tid);
        Target::new(s.header.revision, id, s.item(id).unwrap().node.generation)
    };
    let left_target = find(&engine, &snap, "left");

    // Malformed payload -> AppRefused pre-queue.
    assert_eq!(
        post_drop(&mut engine, left_target, "{bad"),
        Verdict::AppRefused
    );
    // Self-before -> AppRefused pre-queue.
    assert_eq!(
        post_drop(&mut engine, left_target, r#"["a","a","left","left"]"#),
        Verdict::AppRefused
    );
    // No-op (a is already immediately before b) -> Dropped at commit.
    assert_eq!(
        post_drop(&mut engine, left_target, r#"["a","b","left","left"]"#),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Dropped);

    // Valid single-list reorder: move "c" before "a".
    assert_eq!(
        post_drop(&mut engine, left_target, r#"["c","a","left","left"]"#),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev2 = engine.take_revision().unwrap().unwrap();
    engine.acknowledge(Acknowledgement::new(
        1,
        rev2.header.revision,
        rev2.header.generation,
    ));
    snap.apply(&rev2).unwrap();
    let log_target = find(&engine, &snap, "log");
    assert_eq!(
        snap.tables()
            .sides
            .texts
            .get(&u64::from(log_target.node))
            .map(|(_, s)| s.as_str()),
        Some("c->a:left->left")
    );

    // Valid cross-list move: move "b" from "left" to end of "right".
    let right_target = find(&engine, &snap, "right");
    assert_eq!(
        post_drop(&mut engine, right_target, r#"["b",null,"left","right"]"#),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev3 = engine.take_revision().unwrap().unwrap();
    engine.acknowledge(Acknowledgement::new(
        1,
        rev3.header.revision,
        rev3.header.generation,
    ));
    snap.apply(&rev3).unwrap();
    assert_eq!(
        snap.tables()
            .sides
            .texts
            .get(&u64::from(log_target.node))
            .map(|(_, s)| s.as_str()),
        Some("b->end:left->right")
    );
}

#[test]
fn grouped_reorder_uses_only_current_rows_in_the_keyed_section() {
    let plan = contract::compile(
        r#"component App:
  state rows = ["a", "b", "c", "d"]
  state log = ""
  action drop(item: string, before: string?, ev: ReorderEvent):
    let b = match before { case some(v) => v, case none => "end" }
    log = `${item}->${b}:${ev.from}->${ev.to}`
    rows = ["c", "d", "a"]
  view:
    column:
      list id="items" listStyle="inset-grouped" reorderdrop=drop height=400:
        section:
          row:
            text "Above"
        section testId="agents":
          header:
            text "Agents"
          for x in rows key=x:
            row height=60:
              box reorderFor="items" display=(x == "d" && log != "" ? "none" : "flex") aria-disabled=(x == "b") disabled=(x == "c") width=44 height=44
              text x
        section:
          row:
            text "Below"
      text log
"#,
    )
    .unwrap();
    use exact_core_plan::{AdmissionHost as Host, StyleColumn};
    for (presenter, column, supported) in [
        (Host::UIKit, StyleColumn::Ios, true),
        (Host::Portable, StyleColumn::Web, true),
        (Host::Portable, StyleColumn::Neutral, false),
        (Host::AppKit, StyleColumn::Ios, false),
        (Host::AndroidCanvas, StyleColumn::Web, false),
        (Host::Gtk, StyleColumn::Web, false),
    ] {
        let admission = exact_core_link::dynamic(column)
            .admit_on(presenter, &plan, |_, _| {})
            .unwrap();
        assert_eq!(
            admission.missing.contains_key("list.section-reorder"),
            !supported,
        );
    }
    let mut engine = CoreEngine::new(&plan, 1, host()).unwrap();
    engine.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    let sync = |engine: &mut CoreEngine, scene: &mut exact_scene::Snapshot| {
        let rev = engine.take_revision().unwrap().unwrap();
        scene.apply(&rev).unwrap();
        engine.acknowledge(Acknowledgement::new(
            1,
            rev.header.revision,
            rev.header.generation,
        ));
        let (list, _) = scene
            .rows::<exact_scene::Reorder>()
            .values()
            .find(|(r, _)| r.role == 0)
            .unwrap();
        let mut section = None;
        engine.test_identifiers(None, |_, id, name| {
            if name == "agents" {
                section = Some(id);
            }
        });
        let mut keys = Vec::new();
        for (row, key) in scene
            .rows::<exact_scene::Reorder>()
            .values()
            .filter(|(r, _)| r.role == 1)
        {
            let card = scene.parent(row.row_node).unwrap();
            assert_eq!(scene.parent(card).unwrap(), section.unwrap());
            keys.push((row.index, key.clone()));
        }
        keys.sort();
        assert_eq!(keys.len(), list.index as usize);
        (
            Target::new(
                scene.header.revision,
                list.node,
                scene.item(list.node).unwrap().node.generation,
            ),
            keys.into_iter().map(|(_, k)| k).collect::<Vec<_>>(),
        )
    };
    let (list, keys) = sync(&mut engine, &mut scene);
    assert_eq!(keys, ["a", "b", "c", "d"]);
    let rows = scene.rows::<exact_scene::Reorder>();
    assert_eq!(rows.len(), 9);
    assert_eq!(
        rows.values()
            .filter(|(r, _)| r.role == 2 && r.flags != 0)
            .count(),
        2
    );
    let send = |engine: &mut CoreEngine, list, value| {
        assert_eq!(post_drop(engine, list, value), Verdict::Queued);
        engine.run()
    };
    for payload in [
        r#"["a","Below","items","items"]"#,
        r#"["Above",null,"items","items"]"#,
        r#"["a","b","items","items"]"#,
        r#"["c",null,"items","items"]"#,
        r#"["b",null,"items","items"]"#,
        r#"["c","a","items","items"]"#,
        r#"["a",null,"other","items"]"#,
    ] {
        assert_eq!(
            send(&mut engine, list, payload),
            Verdict::Dropped,
            "{payload}"
        );
    }
    assert_eq!(
        send(&mut engine, list, r#"["a",null,"items","items"]"#),
        Verdict::Accepted
    );
    let (list, keys) = sync(&mut engine, &mut scene);
    assert_eq!(keys, ["c", "d", "a"]);
    assert!(scene
        .tables()
        .sides
        .texts
        .values()
        .any(|(_, s)| s == "a->end:items->items"));
    for payload in [
        r#"["a","b","items","items"]"#,
        r#"["b","c","items","items"]"#,
        r#"["d","c","items","items"]"#,
    ] {
        assert_eq!(send(&mut engine, list, payload), Verdict::Dropped);
    }
    assert_eq!(
        send(&mut engine, list, r#"["a","c","items","items"]"#),
        Verdict::Accepted
    );
}

fn post_drop(e: &mut CoreEngine, target: Target, value: &str) -> Verdict {
    e.post(Event::Native {
        target,
        kind: NativeEvent::ReorderDrop,
        request: 0,
        value: value.into(),
    })
}

const SECTION: &str = include_str!("../../../../contract/tests/fixtures/section-reorder.contract");

fn first_scene(source: &str) -> exact_scene::Snapshot {
    let plan = contract::compile(source).unwrap();
    let mut engine = CoreEngine::new(&plan, 1, host()).unwrap();
    engine.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    scene
        .apply(&engine.take_revision().unwrap().unwrap())
        .unwrap();
    scene
}

#[test]
fn handlerless_grouped_list_publishes_no_reorder_controls() {
    let scene = first_scene(&SECTION.replace(" reorderdrop=drop", ""));
    assert!(scene.rows::<exact_scene::Reorder>().is_empty());
}

#[test]
fn grouped_reorder_names_grips_without_overriding_the_authored_label() {
    for (attr, title) in [
        (r#"aria-label="""#, "Reorder"),
        ("", "Reorder"),
        (r#"aria-label=(item == "a" ? " " : "")"#, "Reorder"),
        ("aria-label=`Move ${item}`", "Move"),
    ] {
        let scene =
            first_scene(&SECTION.replace("box reorderFor", &format!("box {attr} reorderFor")));
        let rows = scene.rows::<exact_scene::Reorder>();
        let mut count = 0;
        for (grip, _) in rows.values().filter(|(r, _)| r.role == 2) {
            let key = &scene.row::<exact_scene::Reorder>(grip.row_node).unwrap().1;
            assert_eq!(
                scene.row::<exact_scene::Label>(grip.node).unwrap().1,
                format!("{title} {key}")
            );
            assert_eq!(scene.role(grip.node), Some(exact_scene::Role::Button));
            count += 1;
        }
        assert_eq!(count, 2);
    }
}

#[test]
fn inlined_section_row_and_grip_keep_their_identity() {
    let (list, _) = SECTION
        .split_once("            row:\n              box")
        .unwrap();
    let scene = first_scene(&format!(
        r#"{list}            Choice(item)
component Choice(item: string):
  view:
    row:
      Grip()
      text item
component Grip():
  view:
    box reorderFor="items" width=44 height=44
"#
    ));
    let rows = scene.rows::<exact_scene::Reorder>();
    assert_eq!(rows.values().filter(|(r, _)| r.role == 2).count(), 2);
    for (grip, _) in rows.values().filter(|(r, _)| r.role == 2) {
        assert_eq!(scene.parent(grip.node), Some(grip.row_node));
    }
}
