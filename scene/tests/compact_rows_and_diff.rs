//! Equivalence, shrinkage, and wire-fidelity checks for compact `Rows`, direct diff encoding,
//! dense `Snapshot` storage, and `row_pairs`.
use exact_scene::*;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

fn make_item(id: u32, generation: u32, kind: Kind, flags: u32, children: Vec<u32>) -> Item {
    Item {
        node: Node {
            node: id,
            generation,
            kind: kind as u32,
            flags,
            width: 100.0,
            height: 24.0,
            ..Node::default()
        },
        children,
    }
}

#[test]
fn compact_rows_matches_btree_oracle_across_splits_merges_and_serde() {
    let mut rows: Rows<Text> = Rows::new();
    let mut oracle: BTreeMap<u64, (Text, String)> = BTreeMap::new();

    // Sequential ascending build past multiple chunks (0..220).
    for id in 1u32..=220 {
        let val = (Text { node: id, ..Text::default() }, format!("row-{id:04}"));
        assert_eq!(rows.insert(u64::from(id), val.clone()), oracle.insert(u64::from(id), val));
    }
    assert_eq!(rows.len(), oracle.len());
    assert!(rows.iter().eq(oracle.iter()));

    // Out-of-order updates, gaps, and `entry().or_insert_with(...)`.
    for id in [1u32, 64, 65, 128, 129, 220, 300, 15, 99, 180] {
        let val = (Text { node: id, ..Text::default() }, format!("updated-{id}"));
        assert_eq!(rows.insert(u64::from(id), val.clone()), oracle.insert(u64::from(id), val));
    }
    let e_actual = rows
        .entry(250)
        .or_insert_with(|| (Text { node: 250, ..Text::default() }, "via-entry".into()));
    let e_oracle = oracle
        .entry(250)
        .or_insert_with(|| (Text { node: 250, ..Text::default() }, "via-entry".into()));
    assert_eq!(e_actual, e_oracle);
    for key in [251, 250] {
        assert_eq!(rows.entry(key).or_default(), oracle.entry(key).or_default());
    }
    assert!(rows.iter().eq(oracle.iter()));

    // Serde round-trip produces exact map JSON compatible with BTreeMap.
    let json_rows = serde_json::to_string(&rows).unwrap();
    let json_oracle = serde_json::to_string(&oracle).unwrap();
    assert_eq!(json_rows, json_oracle);
    let mut back: Rows<Text> = serde_json::from_str(&json_rows).unwrap();
    assert_eq!(back, rows);
    for (&key, value) in oracle.iter().rev() {
        assert_eq!(back.pop_last(), Some((key, value.clone())));
    }
    assert_eq!(back.pop_last(), None);
    assert!(back.is_empty());

    // Individual removals triggering chunk merges and demotion back to flat and empty.
    for id in (10u32..=190).step_by(2) {
        assert_eq!(rows.remove(&u64::from(id)), oracle.remove(&u64::from(id)));
    }
    assert!(rows.iter().eq(oracle.iter()));
    assert_eq!(format!("{rows:?}"), format!("{oracle:?}"));

    rows.retain(|&k, _| k % 3 == 0);
    oracle.retain(|&k, _| k % 3 == 0);
    assert!(rows.iter().eq(oracle.iter()));

    let remaining: Vec<u64> = oracle.keys().copied().collect();
    for k in remaining {
        assert_eq!(rows.remove(&k), oracle.remove(&k));
    }
    assert!(rows.is_empty());
}

#[test]
fn producer_diff_handles_text_edit_reparent_reorder_generation_bump_and_range_retire() {
    let mut base = Tables { roots: vec![1], ..Tables::default() };
    let list_children: Vec<u32> = (10..210).collect();
    base.items.push(make_item(1, 1, Kind::Box, 0, vec![2, 3, 4]));
    base.items.push(make_item(2, 1, Kind::Scroll, flag::SCROLLS, list_children));
    for id in 10u32..210 {
        base.items.push(make_item(id, 1, Kind::Text, 0, vec![]));
        base.sides
            .texts
            .insert(u64::from(id), (Text { node: id, ..Text::default() }, format!("item-{id}")));
        base.sides.fonts.insert(u64::from(id), (Font { node: id, size: 14.0 }, String::new()));
    }
    base.items.push(make_item(3, 1, Kind::Box, 0, vec![5]));
    base.items.push(make_item(5, 1, Kind::Text, 0, vec![]));
    base.items.push(make_item(4, 1, Kind::Box, 0, vec![]));
    base.sides.texts.insert(5, (Text { node: 5, ..Text::default() }, "initial".into()));

    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = Snapshot::default();
    let mut grid = PixelGrid::default();

    let r1 = producer.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();
    consumer.apply(&r1).unwrap();
    grid.update(&consumer, true, 2.0, &[], std::iter::empty());
    producer.acknowledge(&Acknowledgement::new(1, r1.header.revision, 1)).unwrap();
    assert_eq!(consumer.tables(), base);

    // 1. No-op walk produces no revision.
    assert!(producer.walk_projection(Some(&base), Cow::Borrowed(&base)).unwrap().is_none());

    assert!(Revision::compared(Header::default(), &base, &base).unwrap().is_none());

    // A shorter edit fits in the held string.
    let mut step2 = base.clone();
    let held = consumer.row::<Text>(5).unwrap().1.as_ptr();
    step2.sides.texts.get_mut(&5).unwrap().1 = "edit".into();
    let r2 = producer.walk_projection(Some(&base), Cow::Borrowed(&step2)).unwrap().unwrap();
    let header = Header { roots: 0, tables: 0, ..r2.header };
    assert_eq!(Revision::compared(header, &base, &step2).unwrap().unwrap(), r2);
    assert!(r2.nodes.is_empty() && r2.removals.is_empty() && r2.texts.len() == 1);
    consumer.apply(&r2).unwrap();
    assert_eq!(consumer.row::<Text>(5).unwrap().1.as_ptr(), held);
    producer.acknowledge(&Acknowledgement::new(1, r2.header.revision, 1)).unwrap();
    assert_eq!(consumer.tables(), step2);

    // 3. Reparent node 5 from 3 -> 4, reorder root children, bump generation of 10,
    //    and remove contiguous range 20..180 (exercising `remove_range` and map shrinking).
    let mut step3 = Tables { roots: vec![1], sides: step2.sides.clone(), items: Vec::new() };
    let gone: BTreeSet<u32> = (20u32..180).collect();
    step3.sides.remove_nodes(&gone);
    assert_eq!(step3.sides.texts.len(), 41);
    assert_eq!(step3.sides.fonts.len(), 40);
    assert!(step3.sides.texts.contains_key(&19) && step3.sides.texts.contains_key(&180));
    step3.sides.texts.get_mut(&10).unwrap().1 = "reborn-10".into();
    let kept_list: Vec<u32> = (10u32..210).filter(|id| !gone.contains(id)).collect();
    step3.items.push(make_item(1, 1, Kind::Box, 0, vec![4, 2, 3]));
    step3.items.push(make_item(4, 1, Kind::Box, 0, vec![5]));
    step3.items.push(make_item(5, 1, Kind::Text, 0, vec![]));
    step3.items.push(make_item(2, 1, Kind::Scroll, flag::SCROLLS, kept_list.clone()));
    for id in kept_list {
        let gen = if id == 10 { 2 } else { 1 };
        step3.items.push(make_item(id, gen, Kind::Text, 0, vec![]));
    }
    step3.items.push(make_item(3, 1, Kind::Box, 0, vec![]));

    let r3 = producer.walk_projection(Some(&step2), Cow::Borrowed(&step3)).unwrap().unwrap();
    let header = Header { roots: 0, tables: 0, ..r3.header };
    assert_eq!(Revision::compared(header, &step2, &step3).unwrap().unwrap(), r3);
    assert!(r3.nodes.iter().any(|n| n.node == 5), "reparented node must be emitted");
    assert!(r3.nodes.iter().any(|n| n.node == 10 && n.generation == 2));
    consumer.apply(&r3).unwrap();
    let dirty: Vec<u32> = r3.nodes.iter().map(|n| n.node).collect();
    let removed_nodes =
        r3.removals.iter().filter(|r| r.table == Table::Node as u32).map(|r| r.key as u32);
    grid.update(&consumer, false, 2.0, &dirty, removed_nodes);
    producer.acknowledge(&Acknowledgement::new(1, r3.header.revision, 1)).unwrap();
    assert_eq!(consumer.tables(), step3);
    assert_eq!(consumer.parent(5), Some(4));
    assert_eq!(consumer.row::<Text>(10).unwrap().1, "reborn-10");
    assert!(consumer.item(100).is_none());
    assert!(consumer.row::<Text>(100).is_none());
    assert!(consumer.row::<Font>(100).is_none());

    // 4. Verify `row_pairs` pairs homogeneous leaving and entering list rows accurately.
    let mut list_base = Tables { roots: vec![1], ..Tables::default() };
    list_base.items.push(make_item(1, 1, Kind::Scroll, flag::SCROLLS, vec![10, 20]));
    for root in [10u32, 20] {
        list_base.items.push(make_item(root, 1, Kind::Box, flag::PRESSABLE, vec![root + 1]));
        list_base.items.push(make_item(root + 1, 1, Kind::Text, 0, vec![]));
        list_base.sides.roles.insert(
            u64::from(root),
            (
                Authored { node: root, role: Role::Listitem as u32, ..Default::default() },
                String::new(),
            ),
        );
    }
    let mut list_next = Tables { roots: vec![1], ..Tables::default() };
    list_next.items.push(make_item(1, 1, Kind::Scroll, flag::SCROLLS, vec![20, 30]));
    for root in [20u32, 30] {
        list_next.items.push(make_item(root, 1, Kind::Box, flag::PRESSABLE, vec![root + 1]));
        list_next.items.push(make_item(root + 1, 1, Kind::Text, 0, vec![]));
        list_next.sides.roles.insert(
            u64::from(root),
            (
                Authored { node: root, role: Role::Listitem as u32, ..Default::default() },
                String::new(),
            ),
        );
    }
    let mut lp = Producer::new(2, 1).unwrap();
    let lr1 = lp.walk_projection(None, Cow::Borrowed(&list_base)).unwrap().unwrap();
    lp.acknowledge(&Acknowledgement::new(2, lr1.header.revision, 1)).unwrap();
    let lr2 = lp.walk_projection(Some(&list_base), Cow::Borrowed(&list_next)).unwrap().unwrap();
    let pairs = exact_scene::row_pairs::collect_from_revision(&list_base, &lr2, &[1], None);
    assert_eq!(pairs, vec![Replace::new(30, 10)]);
}

#[test]
fn gapped_multi_run_retirement_and_small_localized_diffs_match_fresh_tables() {
    // Persistent dividers separate the cards into disjoint runs of retiring ids.
    let build = |base_id: u32, variant: u32| {
        let mut t = Tables { roots: vec![1], ..Tables::default() };
        let mut kids = Vec::new();
        for c in 0..40u32 {
            if c > 0 && c % 10 == 0 {
                kids.push(10 + c / 10);
            }
            kids.push(base_id + c * 3 + (c / 10) * 5);
        }
        t.items.push(make_item(1, 1, Kind::Box, 0, vec![2, 3]));
        t.items.push(make_item(2, 1, Kind::Scroll, flag::SCROLLS, kids));
        for c in 0..40u32 {
            if c > 0 && c % 10 == 0 {
                let pin = 10 + c / 10;
                t.items.push(make_item(pin, 1, Kind::Box, 0, vec![]));
                t.sides.paints.insert(
                    u64::from(pin),
                    (Paint { node: pin, ..Default::default() }, String::new()),
                );
            }
            let cid = base_id + c * 3 + (c / 10) * 5;
            let txt = cid + 1;
            let badge = cid + 2;
            t.items.push(make_item(cid, 1, Kind::Box, flag::PRESSABLE, vec![txt, badge]));
            t.items.push(make_item(txt, 1, Kind::Text, 0, vec![]));
            t.items.push(make_item(badge, 1, Kind::Text, 0, vec![]));
            t.sides.texts.insert(
                u64::from(txt),
                (Text { node: txt, ..Default::default() }, format!("v{variant}-card-{c}")),
            );
            t.sides.texts.insert(
                u64::from(badge),
                (Text { node: badge, ..Default::default() }, format!("b{c}")),
            );
            t.sides.fonts.insert(u64::from(txt), (Font { node: txt, size: 14.0 }, String::new()));
            t.sides
                .paints
                .insert(u64::from(cid), (Paint { node: cid, ..Default::default() }, String::new()));
        }
        t.items.push(make_item(3, 1, Kind::Text, 0, vec![]));
        t.sides.texts.insert(3, (Text { node: 3, ..Default::default() }, "footer".into()));
        t
    };

    let s1 = build(100, 1);
    let s2 = build(1000, 2);
    let mut prod = Producer::new(9, 1).unwrap();
    let mut snap = Snapshot::default();

    let r1 = prod.walk_projection(None, Cow::Borrowed(&s1)).unwrap().unwrap();
    snap.apply(&r1).unwrap();
    prod.acknowledge(&Acknowledgement::new(9, r1.header.revision, 1)).unwrap();
    assert_eq!(snap.tables(), s1);

    // Change the footer without moving it.
    let mut geom = s1.clone();
    geom.items.last_mut().unwrap().node.height = 48.0;
    geom.sides.texts.get_mut(&3).unwrap().1 = "footer-edited".into();
    let r2 = prod.walk_projection(Some(&s1), Cow::Borrowed(&geom)).unwrap().unwrap();
    assert_eq!(r2.nodes.len(), 1);
    assert_eq!(r2.nodes[0].node, 3);
    assert!(r2.removals.is_empty());
    snap.apply(&r2).unwrap();
    prod.acknowledge(&Acknowledgement::new(9, r2.header.revision, 1)).unwrap();
    assert_eq!(snap.tables(), geom);

    // Add and remove a popover while keeping the list.
    let mut pop = geom.clone();
    pop.items[0].children.push(9001);
    pop.items.push(make_item(9001, 1, Kind::Text, 0, vec![]));
    pop.sides.texts.insert(9001, (Text { node: 9001, ..Default::default() }, "tip".into()));
    let r3 = prod.walk_projection(Some(&geom), Cow::Borrowed(&pop)).unwrap().unwrap();
    assert_eq!(r3.nodes.len(), 2);
    assert!(r3.removals.is_empty());
    snap.apply(&r3).unwrap();
    prod.acknowledge(&Acknowledgement::new(9, r3.header.revision, 1)).unwrap();
    assert_eq!(snap.tables(), pop);

    let r4 = prod.walk_projection(Some(&pop), Cow::Borrowed(&geom)).unwrap().unwrap();
    assert_eq!(r4.nodes.len(), 1);
    assert_eq!(r4.removals.len(), 1);
    snap.apply(&r4).unwrap();
    prod.acknowledge(&Acknowledgement::new(9, r4.header.revision, 1)).unwrap();
    assert_eq!(snap.tables(), geom);

    // Replace the cards in both directions.
    let r5 = prod.walk_projection(Some(&geom), Cow::Borrowed(&s2)).unwrap().unwrap();
    snap.apply(&r5).unwrap();
    prod.acknowledge(&Acknowledgement::new(9, r5.header.revision, 1)).unwrap();
    assert_eq!(snap.tables(), s2);

    let r6 = prod.walk_projection(Some(&s2), Cow::Borrowed(&s1)).unwrap().unwrap();
    snap.apply(&r6).unwrap();
    prod.acknowledge(&Acknowledgement::new(9, r6.header.revision, 1)).unwrap();
    assert_eq!(snap.tables(), s1);
}

#[test]
fn shared_chunks_resend_text_at_replaced_generations() {
    let mut before = Tables::default();
    for node in 1..=192 {
        before.roots.push(node);
        before.items.push(make_item(node, 1, Kind::Text, 0, vec![]));
        before
            .sides
            .texts
            .insert(node.into(), (Text { node, ..Default::default() }, format!("row {node}")));
    }
    let mut after = before.clone();
    // The producer shares every chunk. Apply must merge the replacement
    // generations back between the surviving rows.
    let replaced = std::iter::once(64).chain((65..=191).step_by(2));
    for node in replaced.clone() {
        after.items[node as usize - 1].node.generation += 1;
    }
    let mut producer = Producer::new(1, 1).unwrap();
    producer.walk_projection(None, Cow::Borrowed(&before)).unwrap();
    producer.acknowledge(&Acknowledgement::new(1, 1, 1)).unwrap();
    let delta = producer.walk_projection(Some(&before), Cow::Borrowed(&after)).unwrap().unwrap();
    assert!(delta.texts.iter().map(|t| t.node).eq(replaced));
    assert_eq!(producer.snapshot().tables(), after);
}

#[test]
fn compact_maps_preserve_sparse_ids_sentinel_parents_and_hole_demotion() {
    // 1. High sparse ids + `u32::MAX` as both parent and node id must round-trip cleanly.
    let sparse_root = u32::MAX;
    let sparse_child = u32::MAX - 1;
    let high_sibling = 1_000_042;
    let mut sparse = Tables { roots: vec![sparse_root], ..Tables::default() };
    sparse.items.push(make_item(sparse_root, 1, Kind::Box, 0, vec![sparse_child, high_sibling]));
    sparse.items.push(make_item(sparse_child, 1, Kind::Text, 0, vec![]));
    sparse.items.push(make_item(high_sibling, 1, Kind::Text, 0, vec![]));
    sparse.items[0].node.x = 1.25;
    sparse.items[0].node.y = 2.5;
    sparse.items[1].node.y = 3.25;
    sparse.items[2].node.y = 11.75;

    let mut prod = Producer::new(10, 1).unwrap();
    let mut snap = Snapshot::default();
    let mut grid = PixelGrid::default();
    let w = prod.walk_projection(None, Cow::Borrowed(&sparse)).unwrap().unwrap();
    snap.apply(&w).unwrap();
    grid.update(&snap, true, 2.0, &[], std::iter::empty());
    prod.acknowledge(&Acknowledgement::new(10, w.header.revision, 1)).unwrap();
    assert_eq!(snap.parent(sparse_root), None);
    assert_eq!(snap.parent(sparse_child), Some(sparse_root));
    assert_eq!(snap.parent(high_sibling), Some(sparse_root));
    assert_eq!(snap.tables(), sparse);
    let expected_frame = grid.frame(Some(sparse_root), [0.0, 3.25, 100.0, 24.0]);

    // 2. Dense build -> heavy front-hole retirement demotes dense storage cleanly to sparse
    //    while matching a fresh snapshot and pixel grid bit-for-bit.
    let mut dense = Tables { roots: vec![1], ..Tables::default() };
    dense.items.push(make_item(1, 1, Kind::Box, 0, (2..=512).collect()));
    for id in 2..=512u32 {
        let mut item = make_item(id, 1, Kind::Text, 0, vec![]);
        item.node.y = (id as f32) * 0.375;
        dense.items.push(item);
    }
    let mut prod2 = Producer::new(11, 1).unwrap();
    let mut snap2 = Snapshot::default();
    let mut grid2 = PixelGrid::default();
    let r1 = prod2.walk_projection(None, Cow::Borrowed(&dense)).unwrap().unwrap();
    snap2.apply(&r1).unwrap();
    grid2.update(&snap2, true, 2.0, &[], std::iter::empty());
    prod2.acknowledge(&Acknowledgement::new(11, r1.header.revision, 1)).unwrap();

    // Keep only root 1 and tail ids 501..=512 (triggers dense -> overflow demotion in maybe_shrink).
    let mut holed = Tables { roots: vec![1], ..Tables::default() };
    holed.items.push(make_item(1, 1, Kind::Box, 0, (501..=512).collect()));
    for id in 501..=512u32 {
        let mut item = make_item(id, 1, Kind::Text, 0, vec![]);
        item.node.y = (id as f32) * 0.375;
        holed.items.push(item);
    }
    let r2 = prod2.walk_projection(Some(&dense), Cow::Borrowed(&holed)).unwrap().unwrap();
    snap2.apply(&r2).unwrap();
    let dirty: Vec<u32> = r2.nodes.iter().map(|n| n.node).collect();
    let removed =
        r2.removals.iter().filter(|r| r.table == Table::Node as u32).map(|r| r.key as u32);
    grid2.update(&snap2, false, 2.0, &dirty, removed);
    assert_eq!(snap2.tables(), holed);
    for id in 501..=512u32 {
        assert_eq!(snap2.parent(id), Some(1));
        assert!(snap2.item(id).is_some());
    }
    assert!(snap2.item(250).is_none());
    assert_eq!(snap2.parent(250), None);
    let mut fresh_snap = Snapshot::default();
    let mut fresh_grid = PixelGrid::default();
    let fresh_rev = Producer::new(12, 1)
        .unwrap()
        .walk_projection(None, Cow::Borrowed(&holed))
        .unwrap()
        .unwrap();
    fresh_snap.apply(&fresh_rev).unwrap();
    fresh_grid.update(&fresh_snap, true, 2.0, &[], std::iter::empty());
    for id in 501..=512u32 {
        let n = &holed.items[(id - 500) as usize].node;
        let rect = [n.x, n.y, n.width, n.height].map(f64::from);
        assert_eq!(grid2.frame(Some(1), rect), fresh_grid.frame(Some(1), rect));
    }
    assert_eq!(expected_frame[2], 100.0);
}

#[test]
fn producer_prefix_suffix_diff_matches_reference_across_outer_reparent_and_duplicates() {
    // Prefix: nodes 1..=20, middle: list 21 with children 100..260, suffix: nodes 300..=320.
    let build = |list_kids: Vec<u32>, move_to_prefix: bool| {
        let mut t = Tables { roots: vec![1], ..Tables::default() };
        let mut root_kids: Vec<u32> = (2..=20).collect();
        root_kids.push(21);
        root_kids.extend(300..=320);
        t.items.push(make_item(1, 1, Kind::Box, 0, root_kids));
        for id in 2..=20u32 {
            let kids = if move_to_prefix && id == 10 { vec![150] } else { vec![] };
            t.items.push(make_item(id, 1, Kind::Box, 0, kids));
        }
        t.items.push(make_item(21, 1, Kind::Scroll, flag::SCROLLS, list_kids.clone()));
        for &id in &list_kids {
            t.items.push(make_item(id, 1, Kind::Text, 0, vec![]));
        }
        if move_to_prefix {
            t.items.push(make_item(150, 1, Kind::Text, 0, vec![]));
        }
        for id in 300..=320u32 {
            t.items.push(make_item(id, 1, Kind::Text, 0, vec![]));
        }
        t
    };

    let base = build((100..260).collect(), false);
    let mut prod = Producer::new(13, 1).unwrap();
    let r1 = prod.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();
    prod.acknowledge(&Acknowledgement::new(13, r1.header.revision, 1)).unwrap();

    // 1. Large scroll batch inside unchanged prefix + suffix matches Revision::compared exactly.
    let scrolled =
        build((180..340).map(|id| if id >= 300 { id + 100 } else { id }).collect(), false);
    let r2 = prod.walk_projection(Some(&base), Cow::Borrowed(&scrolled)).unwrap().unwrap();
    let header = Header { roots: 0, tables: 0, ..r2.header };
    assert_eq!(Revision::compared(header, &base, &scrolled).unwrap().unwrap(), r2);
    prod.acknowledge(&Acknowledgement::new(13, r2.header.revision, 1)).unwrap();

    // 2. Reparenting a retained node out of the middle into an unchanged prefix parent emits the moved node.
    let moved = build(
        (180..340)
            .map(|id| if id >= 300 { id + 100 } else { id })
            .filter(|&id| id != 150)
            .collect(),
        true,
    );
    let r3 = prod.walk_projection(Some(&scrolled), Cow::Borrowed(&moved)).unwrap().unwrap();
    let header3 = Header { roots: 0, tables: 0, ..r3.header };
    assert_eq!(Revision::compared(header3, &scrolled, &moved).unwrap().unwrap(), r3);
    assert!(r3.nodes.iter().any(|n| n.node == 150));
    prod.acknowledge(&Acknowledgement::new(13, r3.header.revision, 1)).unwrap();

    // 3. Duplicate id spanning unchanged prefix and changed middle is refused.
    let mut dup = moved.clone();
    dup.items[20].children.push(5);
    dup.items.push(make_item(5, 1, Kind::Text, 0, vec![]));
    assert!(prod.walk_projection(Some(&moved), Cow::Borrowed(&dup)).is_err());

    // 4. Non-list revisions (no Listitem role in rev.roles) take the zero-pair fast exit.
    let mut non_list = moved.clone();
    non_list.items[0].children.push(999);
    non_list.items.push(make_item(999, 1, Kind::Box, 0, vec![]));
    non_list.sides.roles.insert(
        999,
        (Authored { node: 999, role: Role::Dialog as u32, ..Default::default() }, String::new()),
    );
    let r4 = prod.walk_projection(Some(&moved), Cow::Borrowed(&non_list)).unwrap().unwrap();
    assert!(exact_scene::row_pairs::collect_from_revision(&moved, &r4, &[21], None).is_empty());
}
