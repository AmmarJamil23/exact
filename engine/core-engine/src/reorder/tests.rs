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
fn grouped_drop_uses_only_its_section_and_rechecks_the_new_order() {
    let src = r#"component App:
  state rows = ["A:/ß", "B", "C"]
  action drop(item: string, before: string?):
    let rest = rows.filter(k => k != item)
    let i = match before { case some(b) => rest.indexOf(b), case none => rest.length }
    rows = rest.slice(0, i).concat([item]).concat(rest.slice(i))
  view:
    column:
      list id="choices" height=360 listStyle="inset-grouped" reorderdrop=drop:
        section:
          row:
            text "First"
        section:
          header:
            text "Agents"
          for name in rows key=name:
            row height=60:
              box reorderFor="choices" width=44 height=44 touch-action="none"
              text name
        section:
          row:
            text "Last"
"#;
    let plan = alloc::rc::Rc::new(contract::compile(src).unwrap());
    let mut engine = CoreEngine::new(&plan, 1, host()).unwrap();
    assert!(engine.open("/").is_ok());
    let mut snap = exact_scene::Snapshot::default();
    let mut publish = |engine: &mut CoreEngine| {
        let rev = engine.take_revision().unwrap().unwrap();
        engine.acknowledge(Acknowledgement::new(
            1,
            rev.header.revision,
            rev.header.generation,
        ));
        snap.apply(&rev).unwrap();
        let parts = &snap.tables().sides.reorders;
        let list = parts
            .values()
            .find(|(r, _)| r.role == 0)
            .expect("No grouped reorder list in the scene")
            .0
            .node;
        assert_eq!(parts.values().filter(|(r, _)| r.role == 2).count(), 3);
        let mut keys: Vec<_> = parts
            .values()
            .filter(|(r, _)| r.role == 1)
            .map(|(r, key)| (r.index, key.clone()))
            .collect();
        keys.sort();
        (
            Target::new(
                snap.header.revision,
                list,
                snap.item(list).unwrap().node.generation,
            ),
            keys.into_iter().map(|(_, key)| key).collect::<Vec<_>>(),
        )
    };
    let (target, keys) = publish(&mut engine);
    assert_eq!(keys, ["A:/ß", "B", "C"]);
    let send = |engine: &mut CoreEngine, target: Target, before: &str| {
        assert_eq!(
            engine.post(Event::Native {
                target,
                kind: NativeEvent::ReorderDrop,
                request: 0,
                value: format!(r#"["A:/ß",{before},"choices","choices"]"#),
            }),
            Verdict::Queued
        );
        engine.run()
    };
    assert_eq!(send(&mut engine, target, r#""Last""#), Verdict::Dropped);
    assert_eq!(send(&mut engine, target, r#""B""#), Verdict::Dropped);
    assert_eq!(send(&mut engine, target, "null"), Verdict::Accepted);
    let (target, keys) = publish(&mut engine);
    assert_eq!(keys, ["B", "C", "A:/ß"]);
    assert_eq!(send(&mut engine, target, "null"), Verdict::Dropped);
    assert_eq!(send(&mut engine, target, r#""C""#), Verdict::Accepted);
    assert_eq!(publish(&mut engine).1, ["B", "A:/ß", "C"]);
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
    let post_drop = |e: &mut CoreEngine, target: Target, value: &str| {
        e.post(Event::Native {
            target,
            kind: NativeEvent::ReorderDrop,
            request: 0,
            value: value.into(),
        })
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

    // A real item in the destination cannot stand in for a missing source.
    assert_eq!(
        post_drop(&mut engine, left_target, r#"["c","a","absent","left"]"#),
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
