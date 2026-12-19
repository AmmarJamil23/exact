//! Parity, allocation, and wall-time benchmarks for `exact-painted`.
use exact_painted::{read, Read};
use exact_scene::{Header, Item, Kind, Node, Revision, Snapshot, Table, Text, SCHEMA};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

struct CountingAlloc;
static ENABLED: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() && ENABLED.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() && ENABLED.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(new_size, Ordering::Relaxed);
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn measure<T>(f: impl FnOnce() -> T) -> (T, usize, usize, u128) {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    ALLOC_BYTES.store(0, Ordering::SeqCst);
    ENABLED.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    let out = f();
    let ns = t0.elapsed().as_nanos();
    ENABLED.store(false, Ordering::SeqCst);
    (
        out,
        ALLOC_COUNT.load(Ordering::SeqCst),
        ALLOC_BYTES.load(Ordering::SeqCst),
        ns,
    )
}

fn build_scene(rows: u32) -> Snapshot {
    let mut items: Vec<Item> = Vec::new();
    let mut texts: Vec<(u32, String)> = Vec::new();
    let mut next_id = 2u32;
    let mut root_children = Vec::with_capacity(rows as usize);

    for r in 0..rows {
        // Build a nested row: Box -> Box -> Box -> (Text, Button -> Text)
        let row_id = next_id;
        next_id += 1;
        let wrap1 = next_id;
        next_id += 1;
        let wrap2 = next_id;
        next_id += 1;
        let txt = next_id;
        next_id += 1;
        let btn = next_id;
        next_id += 1;
        let btn_lbl = next_id;
        next_id += 1;
        let y = (r as f32) * 32.0;

        root_children.push(row_id);
        items.push(Item {
            node: Node::new(row_id, 1, Kind::Box as u32, 0, 0.0, y, 360.0, 32.0),
            children: vec![wrap1],
        });
        items.push(Item {
            node: Node::new(wrap1, 1, Kind::Box as u32, 0, 4.0, 2.0, 352.0, 28.0),
            children: vec![wrap2],
        });
        items.push(Item {
            node: Node::new(wrap2, 1, Kind::Box as u32, 0, 4.0, 2.0, 344.0, 24.0),
            children: vec![txt, btn],
        });
        items.push(Item {
            node: Node::new(txt, 1, Kind::Text as u32, 0, 0.0, 0.0, 220.0, 20.0),
            children: vec![],
        });
        texts.push((txt, format!("Row {r}: layout and paint projection item")));
        items.push(Item {
            node: Node::new(btn, 1, Kind::Button as u32, 0, 230.0, 0.0, 96.0, 24.0),
            children: vec![btn_lbl],
        });
        items.push(Item {
            node: Node::new(btn_lbl, 1, Kind::Text as u32, 0, 4.0, 2.0, 88.0, 20.0),
            children: vec![],
        });
        texts.push((btn_lbl, format!("Action {r}")));
    }

    let mut all_items = Vec::with_capacity(items.len() + 1);
    all_items.push(Item {
        node: Node::new(
            1,
            1,
            Kind::Box as u32,
            0,
            0.0,
            0.0,
            390.0,
            (rows as f32) * 32.0,
        ),
        children: root_children,
    });
    all_items.extend(items);

    let mut children = vec![1u32];
    let mut nodes = Vec::with_capacity(all_items.len());
    for item in &all_items {
        let offset = children.len() as u32;
        children.extend_from_slice(&item.children);
        nodes.push(Node {
            children_offset: offset,
            children_count: item.children.len() as u32,
            ..item.node
        });
    }
    let mut utf8 = Vec::new();
    let mut text_rows = Vec::with_capacity(texts.len());
    for (node, content) in &texts {
        let offset = utf8.len() as u32;
        utf8.extend_from_slice(content.as_bytes());
        text_rows.push(Text {
            node: *node,
            text_offset: offset,
            text_count: content.len() as u32,
            ..Text::default()
        });
    }
    let header = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 1,
        base: 0,
        whole: 1,
        roots: 1,
        tables: Header::table_bit(Table::Text as u32),
        ..Header::default()
    };
    let rev = Revision {
        header,
        nodes,
        children,
        texts: text_rows,
        utf8,
        ..Revision::default()
    };
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();
    snap
}

#[test]
fn read_and_text_projections_match_expected_structure() {
    let snap = build_scene(12);
    let out: Read = read(&snap).unwrap();
    assert_eq!(out.owned.len(), 12);
    assert_eq!(out.display.len(), 1 + 12 * 5);
    assert!(out
        .display
        .iter()
        .any(|d| d.text.as_deref() == Some("Action 5")));
    let acc = out.accessibility_text();
    let disp = out.display_text();
    assert!(acc.contains("Action 0"));
    assert!(disp.contains("owned=["));
}

#[test]
#[ignore = "release measurement"]
fn bench_painted_read_and_text_formatting() {
    let snap = build_scene(150); // 901 nodes
    let warm = read(&snap).unwrap();
    let _ = warm.accessibility_text();
    let _ = warm.display_text();

    let iters = 50usize;
    let (_, r_allocs, r_bytes, r_ns) = measure(|| {
        let mut total = 0usize;
        for _ in 0..iters {
            let out = read(&snap).unwrap();
            total += out.display.len();
        }
        total
    });
    println!(
        "BENCH painted_read_901nodes: iters={iters} us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        r_ns as f64 / iters as f64 / 1000.0,
        r_allocs as f64 / iters as f64,
        r_bytes as f64 / iters as f64,
    );

    let (_, t_allocs, t_bytes, t_ns) = measure(|| {
        let mut total = 0usize;
        for _ in 0..iters {
            total += warm.accessibility_text().len();
            total += warm.display_text().len();
        }
        total
    });
    println!(
        "BENCH painted_text_901nodes: iters={iters} us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        t_ns as f64 / iters as f64 / 1000.0,
        t_allocs as f64 / iters as f64,
        t_bytes as f64 / iters as f64,
    );
}
