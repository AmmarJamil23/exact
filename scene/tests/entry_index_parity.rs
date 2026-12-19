use exact_scene::{Entry, Header, Node, Presentation, Removal, Revision, Snapshot, Table, SCHEMA};

fn build_whole(entries: &[(u64, u32, u32, u32, u32, u32, u32, u32)], node_count: u32) -> Revision {
    let mut r = Revision::default();
    r.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: 1,
        base: 0,
        generation: 1,
        whole: 1,
        roots: 1,
        tables: Header::table_bit(Table::Node as u32) | Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    r.children.push(1);
    r.nodes.push(Node {
        node: 1,
        children_offset: 1,
        children_count: node_count - 1,
        ..Node::default()
    });
    for id in 2..=node_count {
        r.children.push(id);
    }
    for id in 2..=node_count {
        r.nodes.push(Node {
            node: id,
            children_offset: node_count,
            children_count: 0,
            ..Node::default()
        });
    }
    for &(visit, node, outlet, order, pres, stack, modal_group, col) in entries {
        r.entries.push(Entry::new(visit, node, outlet, order, pres, stack, modal_group, col));
    }
    r
}

#[test]
fn incremental_entry_index_updates_match_fresh_whole_snapshot_across_modal_and_multi_outlet_steps()
{
    let node_count = 32u32;
    let mut live: Vec<(u64, u32, u32, u32, u32, u32, u32, u32)> = (2..=25u32)
        .map(|id| {
            let outlet = if id <= 10 {
                1
            } else if id <= 18 {
                2
            } else {
                3
            };
            let col = (id % 3) as u32;
            (id as u64, id, outlet, id - 2, Presentation::Push as u32, 1, 0, col)
        })
        .collect();

    let mut inc = Snapshot::default();
    inc.apply(&build_whole(&live, node_count)).unwrap();

    let mut rev = 1u64;
    let check_parity = |inc: &Snapshot, live: &[(u64, u32, u32, u32, u32, u32, u32, u32)]| {
        let mut fresh = Snapshot::default();
        fresh.apply(&build_whole(live, node_count)).unwrap();
        for id in 1..=node_count {
            assert_eq!(inc.inert(id), fresh.inert(id), "inert mismatch for node {id}");
        }
    };
    check_parity(&inc, &live);

    // Step 1: batch push > 8 new entries in one delta (spills SmallU64Set inline buffer to heap).
    rev += 1;
    let mut d1 = Revision::default();
    d1.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: rev,
        base: rev - 1,
        generation: 1,
        whole: 0,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    d1.children.push(1);
    for id in 26..=32u32 {
        let row = (id as u64, id, 1, 40 + id, Presentation::Push as u32, 1, 0, 0);
        live.push(row);
        d1.entries.push(Entry::new(row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7));
    }
    inc.apply(&d1).unwrap();
    check_parity(&inc, &live);

    // Step 2: push a sheet modal group covering all other outlets.
    rev += 1;
    let modal = (200u64, 32, 1, 200, Presentation::Sheet as u32, 1, 5, 0);
    live.push(modal);
    let mut d2 = Revision::default();
    d2.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: rev,
        base: rev - 1,
        generation: 1,
        whole: 0,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    d2.children.push(1);
    d2.entries
        .push(Entry::new(modal.0, modal.1, modal.2, modal.3, modal.4, modal.5, modal.6, modal.7));
    inc.apply(&d2).unwrap();
    check_parity(&inc, &live);

    // Step 3: update an already-covered entry's order while modal stays on top (no-op effect).
    rev += 1;
    let mut d3 = Revision::default();
    d3.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: rev,
        base: rev - 1,
        generation: 1,
        whole: 0,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    d3.children.push(1);
    live[0].3 = 99;
    d3.entries.push(Entry::new(
        live[0].0, live[0].1, live[0].2, live[0].3, live[0].4, live[0].5, live[0].6, live[0].7,
    ));
    inc.apply(&d3).unwrap();
    check_parity(&inc, &live);

    // Step 4: dismiss the modal and remove multiple entries at once.
    rev += 1;
    live.retain(|e| e.0 != 200 && e.0 != 32 && e.0 != 31);
    let mut d4 = Revision::default();
    d4.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: rev,
        base: rev - 1,
        generation: 1,
        whole: 0,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    d4.children.push(1);
    for key in [200u64, 32, 31] {
        d4.removals.push(Removal { table: Table::Entry as u32, key });
    }
    inc.apply(&d4).unwrap();
    check_parity(&inc, &live);
}
