use super::*;

#[test]
fn created_rows_do_not_reserve_a_set_of_side_tables_per_node() {
    use core::mem::size_of;
    let payload = size_of::<(SlotId, Item)>();
    let reserved = size_of::<Fresh>();
    assert!(
        reserved <= payload,
        "a fresh node reserves {reserved} bytes for {payload} bytes of identity and item"
    );
}

#[cfg(exact_native)]
#[test]
fn structural_rows_keep_their_storage_through_native_publication() {
    let mut built = Built::default();
    let fresh = built.fresh_rows.get_or_insert_with(Box::default);
    fresh.texts.insert(2, (Default::default(), "Inbox".into()));
    let address = fresh.texts[&2].1.as_ptr();
    built
        .rows
        .labels
        .insert(1, (Default::default(), "Unread".into()));
    let (_, rows, _) = built.native_change();
    assert_eq!(rows.labels[&1].1, "Unread");
    assert_eq!(rows.texts[&2].1.as_ptr(), address, "copied the new text");
    let copy = rows.clone();
    assert_ne!(copy.texts[&2].1.as_ptr(), address);
    built.retain_native_rows(rows);
    assert_eq!(built.fresh_rows.unwrap().texts[&2].1.as_ptr(), address);
}

#[test]
fn structural_rows_move_whole_tables_into_empty_destinations() {
    let mut rows = Sides::default();
    for n in 1..=64 {
        rows.texts.insert(n, (Default::default(), "Subject".into()));
    }
    rows.labels.insert(1, (Default::default(), "Unread".into()));
    let mut held = Sides::default();
    held.labels.insert(1, (Default::default(), "Read".into()));
    held.labels.insert(2, (Default::default(), "Draft".into()));
    let addresses = |s: &Sides| {
        s.texts
            .values()
            .map(core::ptr::from_ref)
            .collect::<Vec<_>>()
    };
    let original = addresses(&rows);
    assert_ne!(addresses(&rows.clone()), original);
    crate::carried::merge_sides(&mut held, rows);
    assert_eq!(held.labels[&1].1, "Unread");
    assert_eq!(held.labels[&2].1, "Draft");
    assert_eq!(addresses(&held), original, "rebuilt the text table");
}

#[test]
fn splice_keeps_adjacent_created_subtrees_together() {
    for width in [8, 360, 8_000] {
        let splice = Splice::new(
            3,
            9,
            1,
            vec![
                Slot::Fresh(0..width),
                Slot::Fresh(width..width + 1),
                Slot::Held(6..8),
                Slot::Fresh(width + 1..width + 4),
            ],
        );
        assert_eq!(splice.len(), width + 6);
        assert_eq!(splice.held, [(6, 8, width + 1)]);
        assert_eq!(splice.parts.len(), 3, "expanded {width} created nodes");
    }
}

#[test]
fn splice_merges_edits_with_created_runs_in_preorder() {
    let item = |node| Item {
        node: Node {
            node,
            ..Node::default()
        },
        ..Item::default()
    };
    let mut built = Built::default();
    built.fresh = (20..28)
        .map(|n| Fresh {
            id: SlotId::initial(n),
            item: item(n),
        })
        .collect();
    built.items = [12, 3, 10, 1, 6, 7].map(|i| (i, item(i as u32))).into();
    // An insertion at the end of a deeper parent shares the next run's start.
    built.splices = vec![
        Splice::new(3, 3, 2, vec![Slot::Fresh(0..2)]),
        Splice::new(
            3,
            9,
            1,
            vec![
                Slot::Fresh(2..4),
                Slot::Held(6..8),
                Slot::Fresh(4..7),
                Slot::Held(3..4),
            ],
        ),
        Splice::new(11, 11, 1, vec![Slot::Fresh(7..8)]),
    ];
    built.index_held();
    let order = |b: &Built| {
        b.ordered_items()
            .iter()
            .map(|i| i.node.node)
            .collect::<Vec<_>>()
    };
    let expected = [1, 20, 21, 22, 23, 6, 7, 24, 25, 26, 3, 10, 27, 12];
    assert_eq!(order(&built), expected);
    built.held.clear();
    assert_ne!(order(&built), expected, "ignored the moved subtrees");
}
