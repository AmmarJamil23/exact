use super::*;
use crate::state::work_tests::allocation_work;

#[test]
fn projected_numeric_updates_share_storage_across_rows() {
    fn sample(n: usize, seed: bool) -> (usize, usize) {
        let items = (1..=n)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            r#"component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [{items}]
  view:
    column(width=800, height=600, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i + t, top=i - t, width=i, height=14)
"#
        );
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        if !seed {
            s.project_positions(|id| Some(id.slot)).unwrap();
        }
        s.action(ActionsId(0), &[]).unwrap();
        let work = allocation_work(|| {
            s.action(ActionsId(0), &[]).unwrap();
        });
        if !seed {
            let (revision, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(revision, 2);
            assert_eq!(offsets.len(), n);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (2, -2)));
        }
        work
    }
    for seed in [false, true] {
        let small = sample(8, seed);
        let large = sample(256, seed);
        eprintln!("seed={seed} allocations and bytes {small:?} {large:?}");
        assert_eq!(large.0 <= small.0 + 4, !seed);
        assert_eq!(large.1 <= small.1 + 32 * 248, !seed);
    }
}

#[test]
fn projected_single_axis_restores_every_row_on_a_late_overflow() {
    let source = r#"component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [1, 2, 3]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i, top=(t == 2 && i == 3 ? 30000 : t - i * 1000), width=2, height=i)
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
    let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
    s.project_positions(|id| Some(id.slot)).unwrap();
    for step in 1..=3 {
        s.action(ActionsId(0), &[]).unwrap();
        plain.action(ActionsId(0), &[]).unwrap();
        if step == 1 {
            let (_, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(offsets.len(), 3);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (0, 1)));
        } else {
            assert!(s.presentation_offsets().is_none());
            for index in 1..=3 {
                let id = s.reader().node_at(index).unwrap().id;
                assert_eq!(s.row_fields(id), plain.row_fields(id));
                assert_eq!(
                    *s.core().computed_style(id).unwrap(),
                    *plain.core().computed_style(id).unwrap()
                );
            }
        }
    }
}

#[test]
fn seeded_projection_prepares_only_pure_arithmetic_and_drops_it_on_relayout() {
    let source = r#"type Row = { id: number, size: number }
fn shift(clock: number, size: number) -> number = clock > 2 ? 0.5 : floor((clock + size) * 2)
component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [Row(id=1, size=2), Row(id=2, size=4)]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for r in data key=r.id:
        box(position="absolute", left=shift(t, r.size), top=t, width=2, height=2)
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
    let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
    session.project_positions(|id| Some(id.slot)).unwrap();
    let region = session.state.as_ref().unwrap().region.as_ref().unwrap();
    let rows = region
        .rows
        .as_ref()
        .unwrap()
        .1
        .downcast_ref::<Rows>()
        .unwrap();
    assert_eq!(rows.projection.as_ref().unwrap().numbers.len(), 1);
    for step in 1..=4 {
        session.action(ActionsId(0), &[]).unwrap();
        plain.action(ActionsId(0), &[]).unwrap();
        if step <= 2 {
            let offsets = session.presentation_offsets().unwrap().1;
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (step * 2, step)));
        } else {
            assert!(session.presentation_offsets().is_none());
            for index in 1..=2 {
                let id = session.reader().node_at(index).unwrap().id;
                assert_eq!(session.row_fields(id), plain.row_fields(id));
            }
        }
    }
}

#[test]
fn seeded_stable_row_reuses_only_unchanged_subtrees() {
    let source = r##"component App:
  state picked = -1
  action pick(n: number):
    picked = n
  view:
    scroll(width="100%", height="100%"):
      for tint, n in ["#182332", "#222332", "#2c2332", "#362332"] key=n:
        button(display="flex", press=pick(n), width="100%", height=48, flex-shrink=0, appearance="none", background-color=(picked == n ? "#008356" : tint)):
          text(`Ticket ${n} end`, color="#ffffff", font-size=16)
"##;
    for changing_label in [false, true] {
        let label = if changing_label { "${picked}" } else { "${n}" };
        let source = source.replace("${n}", label);
        let p = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&p, 1, Default::default()).unwrap();
        let scene = s.reader();
        let buttons = scene.child_order(scene.node_at(0).unwrap().id);
        let colors = ["#182332", "#222332", "#2c2332", "#362332"];
        assert_eq!(buttons.len() as usize, colors.len());
        for (selected, expected) in [(1, 1), (3, 2), (7, 1), (8, 0), (0, 1)] {
            let before = s.core().table_work().read();
            if selected < colors.len() {
                s.dispatch(
                    buttons.get(selected as u32).unwrap(),
                    EventKind::Press,
                    None,
                )
                .unwrap();
            } else {
                s.action(ActionsId(0), &[Value::Number(selected as f64)])
                    .unwrap();
            }
            let work = s.core().table_work().read();
            if cfg!(debug_assertions) {
                assert_eq!(
                    work.rows_rendered - before.rows_rendered,
                    if changing_label { 4 } else { expected }
                );
            }
            let live = s.reader();
            for (i, &color) in colors.iter().enumerate() {
                let id = buttons.get(i as u32).unwrap();
                let want = if selected == i { "#008356" } else { color };
                assert!(
                    s.row_fields(id).iter().any(|(field, value)| matches!(
                        field,
                        Field::HostStyle(_)
                    ) && value
                        .as_ref()
                        .and_then(Value::as_str)
                        == Some(want)),
                    "{i}: {:?}",
                    s.row_fields(id)
                );
                let child = live.child_order(id).get(0).unwrap();
                let n = if changing_label { selected } else { i };
                assert_eq!(
                    live.get(child).unwrap().text.try_string().unwrap(),
                    format!("Ticket {n} end")
                );
            }
        }
    }
}

#[test]
fn seeded_stable_row_subscribes_to_the_new_branch_even_for_equal_colors() {
    let source = r##"component App:
  state swapped = false
  state a = "#112233"
  state b = "#112233"
  action flip():
    swapped = true
  action edit():
    b = "#445566"
  view:
    column:
      for i in [1, 2] key=i:
        box(background-color=(swapped ? b : a)):
          text("Child")
"##;
    let p = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Default::default()).unwrap();
    s.action(ActionsId(0), &[]).unwrap();
    s.action(ActionsId(1), &[]).unwrap();
    let scene = s.reader();
    let rows = scene.child_order(scene.node_at(0).unwrap().id);
    assert_eq!(rows.len(), 2);
    for i in 0..rows.len() {
        assert!(s
            .row_fields(rows.get(i).unwrap())
            .iter()
            .any(|(_, value)| value.as_ref().and_then(Value::as_str) == Some("#445566")));
    }
}

#[test]
fn seeded_prepared_axes_stage_only_displacements() {
    fn sample(n: usize, seed: bool) -> (usize, usize) {
        let items = (1..=n)
            .map(|i| format!("Row(id={i}, size={i})"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            r#"type Row = {{ id: number, size: number }}
fn shift(clock: number, size: number) -> number = clock > 2 ? (size == {n} ? 0.5 : clock) : floor((clock + size) * 2)
component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [{items}]
  view:
    column(width=800, height=600, position="relative", overflow="hidden"):
      for r in data key=r.id:
        box(position="absolute", left=shift(t, r.size), top=shift(t, r.id) * 2, width=r.id, height=14)
"#
        );
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        if !seed {
            s.project_positions(|id| Some(id.slot)).unwrap();
            let region = s.state.as_ref().unwrap().region.as_ref().unwrap();
            let rows = region
                .rows
                .as_ref()
                .unwrap()
                .1
                .downcast_ref::<Rows>()
                .unwrap();
            assert_eq!(rows.projection.as_ref().unwrap().numbers.len(), 2);
        }
        s.action(ActionsId(0), &[]).unwrap();
        let work = allocation_work(|| {
            s.action(ActionsId(0), &[]).unwrap();
        });
        if !seed {
            let (revision, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(revision, 2);
            assert_eq!(offsets.len(), n);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (4, 8)));
            // A fraction on the final row must also restore the preceding rows.
            let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
            for _ in 0..2 {
                plain.action(ActionsId(0), &[]).unwrap();
            }
            for _ in 0..2 {
                s.action(ActionsId(0), &[]).unwrap();
                plain.action(ActionsId(0), &[]).unwrap();
                assert!(s.presentation_offsets().is_none());
                for index in 1..=n as u32 {
                    let id = s.reader().node_at(index).unwrap().id;
                    assert_eq!(s.row_fields(id), plain.row_fields(id));
                    assert_eq!(
                        *s.core().computed_style(id).unwrap(),
                        *plain.core().computed_style(id).unwrap()
                    );
                }
            }
        }
        work
    }
    for seed in [false, true] {
        let small = sample(8, seed);
        let large = sample(256, seed);
        eprintln!("seed={seed} allocations and bytes {small:?} {large:?}");
        assert_eq!(large.0 <= small.0 + 4, !seed);
        assert_eq!(large.1 <= small.1 + 12 * 248, !seed);
    }
}
