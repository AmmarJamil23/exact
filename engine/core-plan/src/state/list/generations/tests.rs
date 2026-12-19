use super::*;

#[test]
fn refreshing_retained_rows_keeps_their_slots_without_reading_the_order_again() {
    let plan = contract::compile(r##"component App:
  state rows: number[] = []
  state tint = false
  action load(data: number[]):
    rows = data
  action change:
    tint = !tint
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=360 width=120 testId="list":
      for i in rows key=i:
        view height=24 background-color=(tint ? "#ffffff" : "#000000")
"##).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 360 * 64)).unwrap();
    let id = s.target("list").unwrap();
    let data = Value::list((0..200).map(|i| Value::Number(i as f64)).collect());
    s.action(exact_plan::ActionsId(0), &[data]).unwrap();
    for offset in [1200., 1440., 1200.] {
        for _ in 0..5 {
            if s.report_window(id, offset).unwrap().measured {
                break;
            }
        }
        let held = s.list(id).unwrap().mounts.live.clone();
        assert!(held.len() > 64);
        let before = s.core().order_counters(id).tree_steps;
        s.action(exact_plan::ActionsId(1), &[]).unwrap();
        assert_eq!(s.core().order_counters(id).tree_steps, before);
        let list = s.list(id).unwrap();
        assert_eq!(list.mounts.live, held);
        let order = s.reader().child_order(id);
        assert_eq!(order.len() as usize, list.mounted.len());
        for (at, m) in list.mounted.iter().enumerate() {
            assert_eq!(m.slot, order.get(at as u32));
        }
    }
}

/// The generation after the last is 1, as the current engine's slot wraps
/// (`kernel/src/arena.rs`, `alloc`), and the turn that mounts it is not refused.
#[test]
fn the_generation_after_the_last_is_one() {
    let mut mounts = Mounts {
        retired: vec![u32::MAX, 7],
        live: BTreeMap::new(),
    };
    let [first, second] = [0, 1].map(|slot| SlotId {
        slot,
        generation: 0,
    });
    mounts.take(first);
    mounts.take(second);
    assert_eq!([mounts.live[&first], mounts.live[&second]], [8, 1]);
}
