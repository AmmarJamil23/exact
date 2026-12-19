//! Regression, parity, and counting-allocator checks for compact scene tables and indexes.
use exact_scene::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::borrow::Cow;
use std::cell::Cell;
use std::time::Instant;

struct CountingAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
    static PEAK_BYTES: Cell<isize> = const { Cell::new(0) };
    static TOTAL_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            LIVE_BYTES.with(|c| {
                let next = c.get() + layout.size() as isize;
                c.set(next);
                PEAK_BYTES.with(|p| {
                    if next > p.get() {
                        p.set(next);
                    }
                });
            });
            LIVE_ALLOCS.with(|c| c.set(c.get() + 1));
            TOTAL_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.with(|c| c.set(c.get() - layout.size() as isize));
        LIVE_ALLOCS.with(|c| c.set(c.get() - 1));
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = System.realloc(ptr, layout, new_size);
        if !next.is_null() {
            LIVE_BYTES.with(|c| {
                let cur = c.get() + new_size as isize - layout.size() as isize;
                c.set(cur);
                PEAK_BYTES.with(|p| {
                    if cur > p.get() {
                        p.set(cur);
                    }
                });
            });
            TOTAL_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy, Debug)]
struct Stats {
    retained_bytes: isize,
    retained_allocs: isize,
    peak_bytes: isize,
    total_allocs: usize,
    elapsed_ns: u128,
}

fn measure<T>(f: impl FnOnce() -> T) -> (T, Stats) {
    let b0 = LIVE_BYTES.with(Cell::get);
    let a0 = LIVE_ALLOCS.with(Cell::get);
    let t0 = TOTAL_ALLOCS.with(Cell::get);
    PEAK_BYTES.with(|p| p.set(b0));
    let start = Instant::now();
    let out = f();
    let elapsed_ns = start.elapsed().as_nanos();
    let b1 = LIVE_BYTES.with(Cell::get);
    let a1 = LIVE_ALLOCS.with(Cell::get);
    let p1 = PEAK_BYTES.with(Cell::get);
    let t1 = TOTAL_ALLOCS.with(Cell::get);
    (
        out,
        Stats {
            retained_bytes: b1 - b0,
            retained_allocs: a1 - a0,
            peak_bytes: p1 - b0,
            total_allocs: t1 - t0,
            elapsed_ns,
        },
    )
}

fn make_item(id: u32, generation: u32, kind: Kind, flags: u32, children: Vec<u32>) -> Item {
    Item {
        node: Node {
            node: id,
            generation,
            kind: kind as u32,
            flags,
            width: 120.0,
            height: 24.0,
            ..Node::default()
        },
        children,
    }
}

fn build_large_tables(rows: u32, visits: u32) -> Tables {
    let mut tables = Tables { roots: vec![1], ..Tables::default() };
    let mut root_kids = Vec::with_capacity((rows + visits + 1) as usize);
    for i in 0..visits {
        root_kids.push(2 + i);
    }
    let modal_node = 2 + visits;
    root_kids.push(modal_node);
    let first_row = modal_node + 1;
    for i in 0..rows {
        root_kids.push(first_row + i * 2);
    }
    tables.items.push(make_item(1, 1, Kind::Box, 0, root_kids));
    for i in 0..visits {
        let id = 2 + i;
        tables.items.push(make_item(id, 1, Kind::Box, 0, vec![]));
        let entry = Entry::new(u64::from(id), id, 1, i, Presentation::Push as u32, 1, 0, i % 3);
        tables.sides.entries.insert(entry.visit, (entry, format!("/route/{i}")));
    }
    tables.items.push(make_item(modal_node, 1, Kind::Box, 0, vec![]));
    for i in 0..rows {
        let box_id = first_row + i * 2;
        let text_id = box_id + 1;
        tables.items.push(make_item(box_id, 1, Kind::Box, flag::PRESSABLE, vec![text_id]));
        tables.items.push(make_item(text_id, 1, Kind::Text, 0, vec![]));
        tables.sides.paints.insert(
            u64::from(box_id),
            (
                Paint { node: box_id, background_light: 0xfff8f8f8, ..Paint::default() },
                String::new(),
            ),
        );
        tables.sides.texts.insert(
            u64::from(text_id),
            (Text { node: text_id, ..Text::default() }, format!("Row item {i}")),
        );
        tables
            .sides
            .fonts
            .insert(u64::from(text_id), (Font { node: text_id, size: 14.0 }, String::new()));
        tables.sides.colours.insert(
            u64::from(text_id),
            (TextColour { node: text_id, light: 0xff111111, dark: 0xffeeeeee }, String::new()),
        );
        if i % 4 == 0 {
            tables.sides.roles.insert(
                u64::from(box_id),
                (
                    Authored { node: box_id, role: Role::Listitem as u32, ..Authored::default() },
                    String::new(),
                ),
            );
        }
    }
    tables
}

#[test]
fn decode_apply_and_entry_index_round_trip_across_flat_and_tree_thresholds() {
    for visits in [8u32, 32, 96] {
        let base = build_large_tables(140, visits);
        let mut prod = Producer::new(1, 1).unwrap();
        let whole = prod.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();
        let decoded = Tables::of(&whole).unwrap();
        assert_eq!(decoded, base);

        let mut snap = Snapshot::default();
        snap.apply(&whole).unwrap();
        assert_eq!(snap.tables(), base);
        assert_eq!(snap.entries().len(), visits as usize);

        // Push a modal sheet overlay, verify inertness, then dismiss it.
        let modal_id = 2 + visits;
        let mut sheet = Revision::default();
        sheet.header = Header {
            schema: SCHEMA,
            session: 1,
            revision: 2,
            base: 1,
            generation: 1,
            roots: 1,
            tables: Header::table_bit(Table::Entry as u32),
            ..Header::default()
        };
        sheet.children.push(1);
        sheet.entries.push(Entry::new(
            999_001,
            modal_id,
            1,
            visits + 10,
            Presentation::Sheet as u32,
            1,
            7,
            0,
        ));
        snap.apply(&sheet).unwrap();
        assert!(snap.inert(2));
        assert!(!snap.inert(modal_id));

        let mut dismiss = Revision::default();
        dismiss.header = Header {
            schema: SCHEMA,
            session: 1,
            revision: 3,
            base: 2,
            generation: 1,
            roots: 1,
            tables: Header::table_bit(Table::Entry as u32),
            ..Header::default()
        };
        dismiss.children.push(1);
        dismiss.removals.push(Removal { table: Table::Entry as u32, key: 999_001 });
        snap.apply(&dismiss).unwrap();
        assert_eq!(snap.tables(), base);
    }
}

#[test]
fn bench_scene_tables_and_entry_index() {
    let bench = std::env::var_os("EXACT_HEAP_BENCH").is_some();
    let (rows, visits, reps) = if bench { (12_000, 32, 9) } else { (150, 12, 1) };

    let base = build_large_tables(rows, visits);
    let mut prod = Producer::new(1, 1).unwrap();
    let whole = prod.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();

    // 1. Tables::of (sides::decode) on 24k-node scene
    let mut decode_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (tables, st) = measure(|| Tables::of(&whole).unwrap());
        assert_eq!(tables.items.len(), base.items.len());
        decode_samples.push(st);
        drop(tables);
    }

    // 2. Snapshot::apply whole 24k-node scene
    let mut apply_samples = Vec::with_capacity(reps);
    let mut base_snap = None;
    for _ in 0..reps {
        let (snap, st) = measure(|| {
            let mut s = Snapshot::default();
            s.apply(&whole).unwrap();
            s
        });
        assert_eq!(snap.roots(), &[1]);
        apply_samples.push(st);
        base_snap = Some(snap);
    }
    let base_snap = base_snap.unwrap();

    // 3. Overlay modal toggle + dismiss on EntryIndex (32 visits)
    let modal_id = 2 + visits;
    let mut push_rev = Revision::default();
    push_rev.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: 2,
        base: 1,
        generation: 1,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    push_rev.children.push(1);
    push_rev.entries.push(Entry::new(
        999_001,
        modal_id,
        1,
        visits + 10,
        Presentation::Sheet as u32,
        1,
        7,
        0,
    ));
    let mut pop_rev = Revision::default();
    pop_rev.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: 3,
        base: 2,
        generation: 1,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    pop_rev.children.push(1);
    pop_rev.removals.push(Removal { table: Table::Entry as u32, key: 999_001 });

    let mut overlay_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut s = base_snap.clone();
        let (_, st) = measure(|| {
            s.apply(&push_rev).unwrap();
            s.apply(&pop_rev).unwrap();
        });
        overlay_samples.push(st);
    }

    // 4. Snapshot::entries() over visits
    let mut entries_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (count, st) = measure(|| {
            let mut total = 0usize;
            for _ in 0..(if bench { 1000 } else { 8 }) {
                total += base_snap.entries().len();
            }
            total
        });
        assert!(count > 0);
        entries_samples.push(st);
    }

    // 5. Diff + sparse update on 24k-node scene
    let mut edited = base.clone();
    let first_text = 2 + visits + 2;
    for i in 0..20u32 {
        let key = u64::from(first_text + i * 2);
        edited.sides.texts.get_mut(&key).unwrap().1 = format!("Edited item {i}");
    }
    let mut diff_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (rev, st) = measure(|| Revision::compared(Header::default(), &base, &edited).unwrap());
        assert!(rev.is_some());
        diff_samples.push(st);
        drop(rev);
    }

    if bench {
        for (name, mut samples) in [
            ("scene_tables_of_24k", decode_samples),
            ("scene_snapshot_apply_whole_24k", apply_samples),
            ("scene_overlay_toggle_32visits", overlay_samples),
            ("scene_snapshot_entries_1k", entries_samples),
            ("scene_diff_sparse_24k", diff_samples),
        ] {
            samples.sort_by_key(|s| s.elapsed_ns);
            let m = samples[samples.len() / 2];
            println!(
                "BENCH {name}: retained_bytes={} retained_allocs={} peak_bytes={} total_allocs={} median_us={:.2}",
                m.retained_bytes,
                m.retained_allocs,
                m.peak_bytes,
                m.total_allocs,
                m.elapsed_ns as f64 / 1000.0
            );
        }
    }
}
