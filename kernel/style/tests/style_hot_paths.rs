//! Parity, allocation, and wall-time benchmarks for kernel style parsing and `StyleTree`.
use exact_kernel_style::generated::{NodeType, PropId, StyleId, StyleMask, StyleProps};
use exact_kernel_style::props::PropValue;
use exact_kernel_style::style::StyleValue;
use exact_kernel_style::style_tree::{StyleOp, StyleTree};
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

fn build_deep_tree(count: u32, with_relative: bool) -> StyleTree {
    let mut tree = StyleTree::new();
    let mut ops = Vec::with_capacity(count as usize * 3);
    for id in 1..=count {
        ops.push(StyleOp::CreateView {
            id,
            node_type: if id % 4 == 0 {
                NodeType::Text
            } else {
                NodeType::View
            },
        });
        let mut patch = StyleProps::default();
        if id == 1 {
            patch
                .set_dynamic(StyleId::FontSize, &StyleValue::Text("18px".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::TextColor, &StyleValue::Text("#223344".into()))
                .unwrap();
        } else if with_relative && id % 3 == 0 {
            patch
                .set_dynamic(StyleId::FontSize, &StyleValue::Text("1.25rem".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::PaddingLeft, &StyleValue::Text("0.5em".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::MarginTop, &StyleValue::Text("1rem".into()))
                .unwrap();
        } else {
            patch
                .set_dynamic(StyleId::PaddingLeft, &StyleValue::Text("12px".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::Width, &StyleValue::Text("100%".into()))
                .unwrap();
        }
        ops.push(StyleOp::SetStyle {
            id,
            patch: Box::new(patch),
        });
        if id == count / 2 {
            ops.push(StyleOp::SetProp {
                id,
                prop: PropId::TestId,
                value: PropValue::from("target-row"),
            });
        }
    }
    // Build a 10-deep tree of fanout groups.
    let group_size = (count / 10).max(2);
    for id in 1..=count {
        let start = id * 2;
        if start <= count {
            let children: Vec<u32> = (start..=(start + 1).min(count)).collect();
            ops.push(StyleOp::SetChildren { id, children });
        }
        let _ = group_size;
    }
    ops.push(StyleOp::AttachRoot { id: 1 });
    tree.apply(&ops).unwrap();
    tree
}

#[test]
fn dimension_and_relative_parsing_preserves_exact_semantics() {
    let mut s = StyleProps::default();
    for (id, raw) in [
        (StyleId::Width, "16px"),
        (StyleId::Height, "100%"),
        (StyleId::MinWidth, "12pt"),
        (StyleId::MaxWidth, "2in"),
        (StyleId::PaddingLeft, "1.5rem"),
        (StyleId::PaddingRight, "0.75em"),
        (StyleId::MarginTop, "2.5cm"),
        (StyleId::MarginBottom, "10mm"),
        (StyleId::Top, "3pc"),
        (StyleId::Left, "50vw"),
        (StyleId::Width, "calc(50% - 12px)"),
        (StyleId::Height, "min(100px, 50%)"),
        (StyleId::Width, "fit-content"),
        (StyleId::Width, "10cqw"),
        (StyleId::PaddingTop, "0"),
    ] {
        s.set_dynamic(id, &StyleValue::Text(raw.into()))
            .unwrap_or_else(|e| panic!("failed {id:?}={raw:?}: {e:?}"));
    }
    // Syntax rejections must still fail cleanly.
    for bad in [
        "16px; color: red",
        "16px !important",
        "16px)",
        "calc(10px +)",
        "10px + 5px",
        "rem",
        "-em",
        "10xx",
    ] {
        assert!(
            s.set_dynamic(StyleId::Width, &StyleValue::Text(bad.into()))
                .is_err(),
            "expected refusal for {bad:?}"
        );
    }
    let mut tree = build_deep_tree(63, true);
    tree.set_root_font_size(20.0).unwrap();
    let n3 = tree.node(3).unwrap();
    assert_eq!(n3.computed_row(StyleId::FontSize, |p| p.font_size), 25.0);
    assert_eq!(
        n3.computed_row(StyleId::PaddingLeft, |p| p.padding_left.clone()),
        exact_kernel_style::style::Dimension::Points(12.5)
    );
    assert_eq!(tree.find_first_by_test_id("target-row"), Some(31));
}

#[test]
#[ignore = "release measurement"]
fn bench_kernel_style_hot_paths() {
    let inputs = [
        (StyleId::Width, "16px"),
        (StyleId::Height, "100%"),
        (StyleId::PaddingLeft, "12px"),
        (StyleId::PaddingRight, "1.5rem"),
        (StyleId::MarginTop, "0.5em"),
        (StyleId::MarginBottom, "12pt"),
        (StyleId::MinWidth, "24px"),
        (StyleId::MaxWidth, "80%"),
        (StyleId::Left, "0"),
        (StyleId::Top, "50vh"),
    ];
    let iters = 5000usize;
    let (_, allocs, bytes, ns) = measure(|| {
        let mut s = StyleProps::default();
        for _ in 0..iters {
            for &(id, txt) in &inputs {
                s.set_dynamic(id, &StyleValue::Text(txt.into())).unwrap();
            }
        }
        s.mask.words[0]
    });
    let calls = iters * inputs.len();
    println!(
        "BENCH style_set_dynamic_50k: total_us={:.1} ns/call={:.1} allocs={allocs} bytes={bytes}",
        ns as f64 / 1000.0,
        ns as f64 / calls as f64,
    );

    let mut rel_tree = build_deep_tree(1023, true);
    let (_, r_allocs, r_bytes, r_ns) = measure(|| {
        for i in 0..50 {
            rel_tree.set_root_font_size(16.0 + (i % 5) as f32).unwrap();
        }
    });
    println!(
        "BENCH style_tree_resolve_rel_1023x50: total_us={:.1} us/pass={:.1} allocs/pass={:.1} bytes/pass={:.1}",
        r_ns as f64 / 1000.0,
        r_ns as f64 / 50.0 / 1000.0,
        r_allocs as f64 / 50.0,
        r_bytes as f64 / 50.0,
    );

    let mut plain_tree = build_deep_tree(1023, false);
    let noop_ops = [StyleOp::SetProp {
        id: 500,
        prop: PropId::Disabled,
        value: PropValue::Bool(false),
    }];
    let (_, p_allocs, p_bytes, p_ns) = measure(|| {
        for _ in 0..200 {
            plain_tree.apply(&noop_ops).unwrap();
        }
    });
    println!(
        "BENCH style_tree_apply_no_rel_1023x200: total_us={:.1} us/pass={:.1} allocs/pass={:.1} bytes/pass={:.1}",
        p_ns as f64 / 1000.0,
        p_ns as f64 / 200.0 / 1000.0,
        p_allocs as f64 / 200.0,
        p_bytes as f64 / 200.0,
    );

    let query_rows = StyleMask::of(StyleId::FontSize)
        .union(StyleMask::of(StyleId::TextColor))
        .union(StyleMask::of(StyleId::ColorScheme))
        .union(StyleMask::of(StyleId::LineHeight));
    let (_, q_allocs, q_bytes, q_ns) = measure(|| {
        let mut acc = 0usize;
        for _ in 0..20 {
            for id in 512..=1023 {
                let n = rel_tree.node(id).unwrap();
                let _ = n.computed(StyleId::ColorScheme);
                let _ = n.computed(StyleId::FontSize);
                let _ = n.computed(StyleId::TextColor);
                let _ = n.computed(StyleId::LineHeight);
                let st = n.computed_style(query_rows);
                acc += usize::from(st.mask.has(StyleId::TextColor));
            }
        }
        acc
    });
    println!(
        "BENCH style_tree_computed_512x20: total_us={:.1} allocs={q_allocs} bytes={q_bytes}",
        q_ns as f64 / 1000.0,
    );
}
