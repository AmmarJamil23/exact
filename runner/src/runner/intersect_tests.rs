use super::*;
use crate::runner::observations::COMPACT_FLOOR;
use exact_kernel::{Kernel, Offer};
use exact_plan::{EventKind, Value};

fn boot(source: &str) -> Runner<()> {
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    lay_out(&mut r);
    r
}

fn deliver(r: &mut Runner<()>, entries: &[Intersection]) {
    assert_eq!(r.intersect_pending(), !entries.is_empty());
    for entry in entries {
        assert!(r.intersect_delivered(entry));
    }
}

fn lay_out(r: &mut Runner<()>) {
    let root = r.kernel().roots()[0];
    r.kernel_mut()
        .compute_layout(root, Offer::definite(400.0, 800.0))
        .unwrap();
}

fn view_by_id(r: &Runner<()>, name: &str) -> ViewId {
    r.kernel()
        .arena()
        .local_id(r.kernel().find_by_id(name)[0].index)
}

fn view_by_test_id(r: &Runner<()>, name: &str) -> ViewId {
    let key = r.kernel().find_first_by_test_id(name).unwrap();
    r.kernel().node_by_key(key).unwrap().id
}

/// Oracle over every remembered site: every live view whose plan node handles `intersect`.
fn oracle_live_intersect_views(r: &Runner<()>) -> Vec<ViewId> {
    let arena = r.kernel().arena();
    let mut views: Vec<ViewId> = r
        .ids
        .sites()
        .filter_map(|(view, node)| {
            let handles = r
                .plan
                .node(node)
                .handlers
                .iter()
                .any(|h| r.plan.handler(h).event == EventKind::Intersect);
            (handles && arena.key_of(view).is_some()).then_some(view)
        })
        .collect();
    views.sort_unstable();
    views
}

fn assert_index_matches_oracle(r: &Runner<()>) {
    let arena = r.kernel().arena();
    let mut indexed: Vec<ViewId> = r
        .ids
        .intersect_views()
        .iter()
        .copied()
        .filter(|&view| arena.key_of(view).is_some())
        .collect();
    indexed.sort_unstable();
    let mut deduped = indexed.clone();
    deduped.dedup();
    assert_eq!(indexed, deduped, "duplicate view in intersect index");
    assert_eq!(indexed, oracle_live_intersect_views(r));
}

#[test]
fn intersect_due_visits_only_intersect_handlers_regardless_of_tree_size() {
    let source = r#"component App
  state showIcons = true
  state extra = 0
  state seenCount = 0
  action seen(e: IntersectionObserverEntry)
    seenCount = seenCount + (e.isIntersecting ? 1 : 0)
  action toggleIcons
    showIcons = !showIcons
  action addExtra
    extra = 400
  action clearAll
    showIcons = false
    extra = 0
  view
    scroll width=400 height=400
      if showIcons
        for i in range(40) key=i
          row height=40 flex-shrink=0
            column width=16 height=16 intersect=seen
              svg width=16 height=16 viewBox="0 0 24 24"
                path d="M 0 0 L 24 24"
                path d="M 24 0 L 0 24"
            for cell in range(10) key=cell
              box width=10 height=10
      for pad in range(extra) key=pad
        box height=10 flex-shrink=0
"#;
    let mut r = boot(source);
    assert!(r.ids.remembered() > 500, "fixture has hundreds of sites");
    // Each appearance report can ask for a wake before the first pump (#1375).
    for _ in 0..40 {
        assert!(r.intersect_pending());
        assert_eq!(r.last_intersect_sites_visited(), 0);
    }
    let due = r.intersect_due();
    assert_eq!(due.len(), 40);
    assert_eq!(
        r.last_intersect_sites_visited(),
        40,
        "must visit only the 40 intersect views, not all {} sites",
        r.ids.remembered()
    );
    assert_index_matches_oracle(&r);
    deliver(&mut r, &due);
    assert!(!r.intersect_pending());
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 40);

    // Growing the tree with non-intersect views does not grow intersect_due's work.
    r.act("addExtra", vec![]).unwrap();
    lay_out(&mut r);
    assert!(r.ids.remembered() > 900);
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 40);

    // Unmounting the 40 icons while >400 other nodes stay live keeps remembered
    // below Ids::retain's threshold; intersect_due prunes the dead intersect views
    // once and visits zero sites afterwards.
    r.act("toggleIcons", vec![]).unwrap();
    lay_out(&mut r);
    assert!(!r.intersect_pending());
    assert_eq!(r.last_intersect_sites_visited(), 40);
    assert!(r.ids.intersect_views().is_empty());
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 0);

    // Remounting brings back 40 fresh observations and visits only those 40.
    r.act("toggleIcons", vec![]).unwrap();
    lay_out(&mut r);
    let remounted = r.intersect_due();
    assert_eq!(remounted.len(), 40);
    assert_eq!(r.last_intersect_sites_visited(), 40);
    assert_index_matches_oracle(&r);
    deliver(&mut r, &remounted);

    // Unmounting enough nodes to trigger Ids::retain during apply clears the
    // intersect index before intersect_due runs, so the next call visits zero sites.
    r.act("clearAll", vec![]).unwrap();
    lay_out(&mut r);
    assert!(r.ids.remembered() < 10, "Ids::retain ran during apply");
    assert!(r.ids.intersect_views().is_empty());
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 0);

    // A plan whose intersect handler is on an unmounted branch visits zero sites.
    let unmounted = r#"component App
  state show = false
  action reveal
    show = true
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  view
    column
      for i in range(200) key=i
        box height=10
      if show
        for j in range(3) key=j
          box height=10 intersect=seen
"#;
    let mut r = boot(unmounted);
    assert!(r.ids.remembered() >= 200);
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 0);
    r.act("reveal", vec![]).unwrap();
    lay_out(&mut r);
    assert_eq!(r.intersect_due().len(), 3);
    assert_eq!(r.last_intersect_sites_visited(), 3);
    assert_index_matches_oracle(&r);

    // A plan with no intersect handlers, and a detached kernel with intersect handlers,
    // both return empty while visiting zero sites.
    let mut plain = boot("component App\n  view\n    column\n      for i in range(100) key=i\n        box height=10\n");
    assert!(plain.intersect_due().is_empty());
    assert_eq!(plain.last_intersect_sites_visited(), 0);

    let detached_plan = contract::compile(source).unwrap();
    let mut detached = Runner::boot(
        detached_plan,
        (),
        Kernel::detached(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(!detached.intersect_pending());
    assert!(detached.intersect_due().is_empty());
    assert_eq!(detached.last_intersect_sites_visited(), 0);
}

#[test]
fn intersect_due_preserves_registration_order_across_root_changes_and_deliveries() {
    let source = r#"component App
  state aRooted = true
  state showA = true
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  action unrootA
    aRooted = false
  action removeA
    showA = false
  action mountA
    showA = true
  view
    scroll width=200 height=100 id="scroller"
      column width=200 height=100 overflow=(aRooted ? "auto" : "visible") flex-shrink=0 id="a-box"
        if showA
          box id="a" width=100 height=50 flex-shrink=0 intersect=seen
      box height=100 flex-shrink=0
      box id="b" width=100 height=50 flex-shrink=0 intersect=seen
      box height=50 flex-shrink=0
      box id="c" width=100 height=50 flex-shrink=0 intersect=seen
      box height=200 flex-shrink=0
"#;
    let mut r = boot(source);
    let scroller = view_by_id(&r, "scroller");
    let a = view_by_id(&r, "a");
    let b = view_by_id(&r, "b");
    let c = view_by_id(&r, "c");

    // Repeated calls before delivery return the exact same mount-ordered batch.
    let first = r.intersect_due();
    let again = r.intersect_due();
    let views = |entries: &[Intersection]| {
        entries
            .iter()
            .map(|e| (e.view, e.is_intersecting))
            .collect::<Vec<_>>()
    };
    assert_eq!(views(&first), [(a, true), (b, false), (c, false)]);
    assert_eq!(views(&again), views(&first));
    assert_eq!(r.last_intersect_sites_visited(), 3);
    deliver(&mut r, &first);
    assert!(r.intersect_due().is_empty());

    // Change A's root and scroll B into view at the same time (C stays out of view).
    // Existing observation B keeps its earlier registration order; A re-observes at the end.
    r.act("unrootA", vec![]).unwrap();
    lay_out(&mut r);
    r.scrolled(Some(scroller), 0.0, 110.0);
    assert!(r.intersect_pending());
    let changed = r.intersect_due();
    assert_eq!(views(&changed), [(b, true), (a, false)]);
    deliver(&mut r, &changed);

    // Bring C into view, then scroll back to 0 so B, C, and re-observed A change together:
    // C keeps its original registration order ahead of re-observed A.
    r.scrolled(Some(scroller), 0.0, 210.0);
    let c_entered = r.intersect_due();
    assert_eq!(views(&c_entered), [(c, true)]);
    assert!(r.intersect_delivered(&c_entered[0]));

    r.scrolled(Some(scroller), 0.0, 0.0);
    let both = r.intersect_due();
    assert_eq!(views(&both), [(b, false), (c, false), (a, true)]);

    // A queued entry whose target was removed and its slot recycled cannot be delivered.
    let queued_a = both[2].clone();
    r.act("removeA", vec![]).unwrap();
    lay_out(&mut r);
    r.act("mountA", vec![]).unwrap();
    lay_out(&mut r);
    assert!(!r.intersect_delivered(&queued_a));
    let new_a = view_by_id(&r, "a");
    assert_ne!(new_a, a);
    let after_remount = r.intersect_due();
    assert_eq!(
        views(&after_remount),
        [(b, false), (c, false), (new_a, true)]
    );
    assert_index_matches_oracle(&r);

    // Keyed moves keep each observation's original registration order.
    let keyed_source = r#"component App
  state reversed = false
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  action flip
    reversed = !reversed
  view
    scroll width=200 height=100 id="scroller"
      box height=120 flex-shrink=0
      for k in (reversed ? [2, 1, 0] : [0, 1, 2]) key=k
        box id=`row-${k}` width=100 height=20 flex-shrink=0 intersect=seen
      box height=200 flex-shrink=0
"#;
    let mut r = boot(keyed_source);
    let scroller = view_by_id(&r, "scroller");
    let v0 = view_by_id(&r, "row-0");
    let v1 = view_by_id(&r, "row-1");
    let v2 = view_by_id(&r, "row-2");
    let initial = r.intersect_due();
    assert_eq!(views(&initial), [(v0, false), (v1, false), (v2, false)]);
    deliver(&mut r, &initial);
    r.act("flip", vec![]).unwrap();
    lay_out(&mut r);
    r.scrolled(Some(scroller), 0.0, 100.0);
    let entered = r.intersect_due();
    assert_eq!(views(&entered), [(v0, true), (v1, true), (v2, true)]);
    assert_eq!(r.last_intersect_sites_visited(), 3);
    assert_index_matches_oracle(&r);
}

#[test]
fn intersect_index_tracks_reload_refused_render_and_row_reuse() {
    // 1. Hot reload via carry + boot_carrying retains views via Ids::kept and indexes all of them.
    let v1 = r#"component App
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  view
    column
      for i in range(5) key=i
        box height=20 intersect=seen
      for p in range(50) key=p
        box height=10
"#;
    let v2 = r#"component App
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  view
    column
      box height=20 intersect=seen
      for i in range(5) key=i
        box height=20 intersect=seen
      for p in range(50) key=p
        box height=10
"#;
    let mut r = boot(v1);
    assert_eq!(r.intersect_due().len(), 5);
    let carried = r.carry();
    assert!(!carried.views.is_empty());
    let mut reloaded = Runner::boot_carrying(
        contract::compile(v2).unwrap(),
        (),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    lay_out(&mut reloaded);
    let due = reloaded.intersect_due();
    assert_eq!(due.len(), 6);
    assert_eq!(reloaded.last_intersect_sites_visited(), 6);
    assert!(due.windows(2).all(|w| w[0].view < w[1].view));
    assert_index_matches_oracle(&reloaded);

    // 2. A refused transactional render rolls back Ids::intersect via IdsCheckpoint.
    let transactional = r#"component App
  state count = 0
  action change(next: number)
    count = next
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  view
    column
      box height=20 intersect=seen
      box height=20 intersect=seen
      if count != 0
        for i in range(5) key=i
          box height=20 intersect=seen
        Candidate(count=count)
component Candidate
  props
    count: number
  state ticks = 0
  task tick when true key=(1 / (count - 1))
    every(10, bump)
  action bump
    ticks = ticks + 1
  view
    text `${ticks}`
"#;
    let mut r = boot(transactional);
    assert!(r.transactional_render());
    let initial = r.intersect_due();
    assert_eq!(initial.len(), 2);
    assert_eq!(r.last_intersect_sites_visited(), 2);
    deliver(&mut r, &initial);
    assert!(r.act("change", vec![Value::Number(1.0)]).is_err());
    assert!(!r.is_poisoned());
    assert!(r.intersect_due().is_empty());
    assert_eq!(
        r.last_intersect_sites_visited(),
        2,
        "refused render must not leak rolled-back intersect views"
    );
    assert_index_matches_oracle(&r);

    r.act("change", vec![Value::Number(2.0)]).unwrap();
    lay_out(&mut r);
    let committed = r.intersect_due();
    assert_eq!(committed.len(), 5);
    assert_eq!(r.last_intersect_sites_visited(), 7);
    assert_index_matches_oracle(&r);

    // 3. Virtualized list with row reuse (rebind) keeps the intersect index accurate.
    let virtualized = r#"component App
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  view
    list testId="items" virtualized=true estimated-item-height=40 height=120
      for item in range(60) key=item
        row height=40
          box width=16 height=16 intersect=seen
          for cell in range(8) key=cell
            box width=10 height=10
"#;
    let mut r = boot(virtualized);
    r.set_row_reuse(true);
    let list = view_by_test_id(&r, "items");
    let report = |r: &mut Runner<()>, offset: f64| {
        let previous = r.collection(list).unwrap();
        r.collection_feedback(crate::CollectionFeedback {
            view: list,
            revision: previous.revision,
            scroll_sequence: previous.scroll_sequence + 1,
            offset,
            port_main: 120.0,
            port_cross: 400.0,
            cross: 400.0,
            padding: [0.0; 2],
            measurements: Vec::new(),
            focus_view: None,
            interaction_view: None,
        })
        .unwrap();
        lay_out(r);
    };
    report(&mut r, 0.0);
    let initial_due = r.intersect_due();
    let live_before = oracle_live_intersect_views(&r).len();
    assert_eq!(initial_due.len(), live_before);
    assert!(live_before > 0 && live_before * 5 < r.ids.remembered());
    assert_index_matches_oracle(&r);
    deliver(&mut r, &initial_due);
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), live_before);

    report(&mut r, 1200.0);
    assert!(r.last_instance_work().rows_rebound > 0);
    let scrolled_due = r.intersect_due();
    assert_index_matches_oracle(&r);
    deliver(&mut r, &scrolled_due);
    let live_after = oracle_live_intersect_views(&r).len();
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), live_after);
}

#[test]
fn intersect_due_compacts_sparse_observations_after_many_to_one_unmount() {
    let source = r#"component App
  state extra = 4095
  state pad = 0
  action setCounts(nextExtra: number, nextPad: number)
    extra = nextExtra
    pad = nextPad
  action seen(e: IntersectionObserverEntry)
    let _ = e.isIntersecting
  view
    scroll width=200 height=100 id="scroller"
      box id="keeper" width=100 height=20 flex-shrink=0 intersect=seen
      for i in range(extra) key=i
        box width=100 height=10 flex-shrink=0 intersect=seen
      for j in range(pad) key=j
        box width=100 height=10 flex-shrink=0
      box height=300 flex-shrink=0
"#;
    let mut r = boot(source);
    let scroller = view_by_id(&r, "scroller");
    let keeper = view_by_id(&r, "keeper");

    let initial = r.intersect_due();
    assert_eq!(initial.len(), 4096);
    assert_eq!(r.last_intersect_sites_visited(), 4096);
    deliver(&mut r, &initial);
    assert_eq!(r.intersections.observed.len(), 4096);
    assert!(r.intersections.observed.capacity() >= 4096);
    assert!(r.ids.intersect_capacity() >= 4096);

    // Unmount 4,095 handlers, leaving only `keeper`. Pruning must shrink both
    // the observation map and intersect index so later scrolls do not scan
    // thousands of empty hash buckets.
    r.act("setCounts", vec![Value::Number(0.0), Value::Number(0.0)])
        .unwrap();
    lay_out(&mut r);
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.intersections.observed.len(), 1);
    assert!(
        r.intersections.observed.capacity() <= COMPACT_FLOOR,
        "sparse observed map retained capacity {} for 1 live handler",
        r.intersections.observed.capacity()
    );
    assert!(
        r.ids.intersect_capacity() <= COMPACT_FLOOR,
        "sparse intersect index retained capacity {} for 1 live handler",
        r.ids.intersect_capacity()
    );
    assert_index_matches_oracle(&r);

    // Subsequent scroll visits only the surviving handler, does not re-shrink,
    // and preserves its observation state across compaction.
    let one_obs_cap = r.intersections.observed.capacity();
    let one_vec_cap = r.ids.intersect_capacity();
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 1);
    assert_eq!(r.intersections.observed.capacity(), one_obs_cap);
    assert_eq!(r.ids.intersect_capacity(), one_vec_cap);
    r.scrolled(Some(scroller), 0.0, 100.0);
    let left = r.intersect_due();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].view, keeper);
    assert!(!left[0].is_intersecting);
    assert_eq!(r.last_intersect_sites_visited(), 1);
    assert!(r.intersect_delivered(&left[0]));
    r.scrolled(Some(scroller), 0.0, 0.0);
    let returned = r.intersect_due();
    assert_eq!(returned.len(), 1);
    assert_eq!(returned[0].view, keeper);
    assert!(returned[0].is_intersecting);
    assert!(r.intersect_delivered(&returned[0]));

    // Intermediate sparse shrink without triggering Ids::retain: both structures
    // compact to O(live) and stay stable across repeated calls (no thrashing).
    r.act(
        "setCounts",
        vec![Value::Number(399.0), Value::Number(300.0)],
    )
    .unwrap();
    lay_out(&mut r);
    let grown = r.intersect_due();
    assert_eq!(grown.len(), 399);
    deliver(&mut r, &grown);
    assert_eq!(r.intersections.observed.len(), 400);
    assert!(r.intersections.observed.capacity() >= 400);
    assert!(r.ids.intersect_capacity() >= 400);

    // Drop to 80 live intersect handlers while 300 non-intersect boxes stay live
    // so Ids::retain does not run and intersect_due performs the pruning itself.
    let remembered_before = r.ids.remembered();
    r.act("setCounts", vec![Value::Number(79.0), Value::Number(300.0)])
        .unwrap();
    lay_out(&mut r);
    assert_eq!(
        r.ids.remembered(),
        remembered_before,
        "Ids::retain should stay below threshold"
    );
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.intersections.observed.len(), 80);
    assert!(r.intersections.observed.capacity() <= 80 * 4);
    assert!(r.ids.intersect_capacity() <= 80 * 4);
    let mid_obs_cap = r.intersections.observed.capacity();
    let mid_vec_cap = r.ids.intersect_capacity();
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 80);
    assert_eq!(r.intersections.observed.capacity(), mid_obs_cap);
    assert_eq!(r.ids.intersect_capacity(), mid_vec_cap);

    // Drop to 1 live handler while still below Ids::retain's threshold.
    r.act("setCounts", vec![Value::Number(0.0), Value::Number(300.0)])
        .unwrap();
    lay_out(&mut r);
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.intersections.observed.len(), 1);
    assert!(r.intersections.observed.capacity() <= COMPACT_FLOOR);
    assert!(r.ids.intersect_capacity() <= COMPACT_FLOOR);
    assert!(r.intersect_due().is_empty());
    assert_eq!(r.last_intersect_sites_visited(), 1);
    assert_index_matches_oracle(&r);
}
