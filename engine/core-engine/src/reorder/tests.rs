use super::*;
use exact_engine_api::{Engine, Viewport};
use exact_scene::{NativeEvent, Reorder};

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
    let mut snap = exact_scene::Snapshot::default();
    present(&mut engine, &mut snap);
    let has = |role, count| {
        snap.rows::<Reorder>()
            .values()
            .any(|(r, _)| r.role == role && r.index == count)
    };
    assert!(has(0, 3) && has(0, 1) && has(1, 0) && has(2, 0));
    let mut targets = std::collections::HashMap::new();
    engine.test_identifiers(None, |_, id, name| {
        let item = snap.item(id).unwrap();
        targets.insert(
            name.to_owned(),
            Target::new(snap.header.revision, id, item.node.generation),
        );
    });
    let left = targets["left"];

    for invalid in ["{bad", r#"["a","a","left","left"]"#] {
        assert_eq!(post_drop(&mut engine, left, invalid), Verdict::AppRefused);
    }
    let right = targets["right"];
    let log = targets["log"].node;
    for (target, payload, expected) in [
        (left, r#"["a","b","left","left"]"#, None),
        (left, r#"["c","a","left","left"]"#, Some("c->a:left->left")),
        (
            right,
            r#"["b",null,"left","right"]"#,
            Some("b->end:left->right"),
        ),
    ] {
        assert_eq!(post_drop(&mut engine, target, payload), Verdict::Queued);
        if let Some(expected) = expected {
            assert_eq!(engine.run(), Verdict::Accepted);
            present(&mut engine, &mut snap);
            assert_eq!(snap.row::<exact_scene::Text>(log).unwrap().1, expected);
        } else {
            assert_eq!(engine.run(), Verdict::Dropped);
        }
    }
}

fn present(engine: &mut CoreEngine, scene: &mut exact_scene::Snapshot) {
    let rev = engine.take_revision().unwrap().unwrap();
    let h = rev.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(1, h.revision, h.generation)),
        Verdict::Accepted
    );
    scene.apply(&rev).unwrap();
}

#[test]
fn grouped_reorder_uses_only_current_rows_in_the_keyed_section() {
    let source = SECTION
        .replace(
            r#"item == "A""#,
            r#"item == "b" || item == "c" || (item == "d" && moved != "ready")"#,
        )
        .replace(
            "rows = rest.slice(0, i).concat([item]).concat(rest.slice(i))",
            r#"rows = ["c", "d", "a"]"#,
        );
    let plan = contract::compile(&source).unwrap();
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
        present(engine, scene);
        let rows = scene.rows::<Reorder>();
        let (list, _) = rows.values().find(|(r, _)| r.role == 0).unwrap();
        let mut section = None;
        let mut keys = Vec::new();
        for (row, key) in rows.values().filter(|(r, _)| r.role == 1) {
            let card = scene.parent(row.row_node).unwrap();
            let parent = scene.parent(card).unwrap();
            assert_eq!(scene.parent(parent), Some(list.node));
            assert_eq!(*section.get_or_insert(parent), parent);
            keys.push((row.index, key.clone()));
        }
        keys.sort();
        assert_eq!(keys.len(), list.index as usize);
        let generation = scene.item(list.node).unwrap().node.generation;
        let target = Target::new(scene.header.revision, list.node, generation);
        (target, keys.into_iter().map(|(_, k)| k).collect::<Vec<_>>())
    };
    let (list, keys) = sync(&mut engine, &mut scene);
    assert_eq!(keys, ["a", "b", "c", "d"]);
    let rows = scene.rows::<Reorder>();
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
    use Verdict::{Accepted, Dropped};
    for payload in [
        r#"["a","Bottom","items","items"]"#,
        r#"["Top",null,"items","items"]"#,
        r#"["a","b","items","items"]"#,
        r#"["c",null,"items","items"]"#,
        r#"["b",null,"items","items"]"#,
        r#"["c","a","items","items"]"#,
        r#"["a",null,"other","items"]"#,
    ] {
        assert_eq!(send(&mut engine, list, payload), Dropped, "{payload}");
    }
    assert_eq!(
        send(&mut engine, list, r#"["a",null,"items","items"]"#),
        Accepted
    );
    let (list, keys) = sync(&mut engine, &mut scene);
    assert_eq!(keys, ["c", "d", "a"]);
    for payload in [
        r#"["a","b","items","items"]"#,
        r#"["b","c","items","items"]"#,
        r#"["d","c","items","items"]"#,
    ] {
        assert_eq!(send(&mut engine, list, payload), Dropped);
    }
    assert_eq!(
        send(&mut engine, list, r#"["a","c","items","items"]"#),
        Accepted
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
