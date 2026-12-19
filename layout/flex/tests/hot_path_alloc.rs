//! Allocation and wall-time benchmarks for simple flex containers.
use exact_layout::*;
use exact_layout_flex::{general_flex_factory, register_flex};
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

fn px(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}

fn build_flex(count: usize, column: bool) -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut flex = BoxStyle::default();
    flex.display = Display::Flex;
    flex.flex_direction = if column {
        FlexDirection::Column
    } else {
        FlexDirection::Row
    };
    flex.gap = [LengthValue::Px(4.0), LengthValue::Px(4.0)];
    flex.padding = [LengthValue::Px(8.0); 4];
    let root = tree.insert(None, flex);
    for i in 0..count {
        let mut child = BoxStyle::default();
        child.display = Display::Block;
        child.size[0] = LengthValue::Px(if column {
            200.0
        } else {
            20.0 + (i % 3) as f32 * 4.0
        });
        child.size[1] = LengthValue::Px(22.0 + (i % 4) as f32 * 2.0);
        if i % 5 == 0 {
            child.flex_grow = 1.0;
        }
        tree.insert(Some(root), child);
    }
    (tree, root)
}

fn make_registry(general: bool) -> SolverRegistry {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
    if general {
        reg.flex = general_flex_factory;
    } else {
        register_flex(&mut reg);
    }
    reg
}

fn solve_once(tree: SimpleTree, root: NodeKey, general: bool) -> LayoutSize {
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(general));
    let sp = ConstraintSpace {
        available: [Available::Definite(px(900)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp, Solver::Flex).unwrap();
    let id = match job.step(&mut Budget::new(u32::MAX)) {
        Poll::Done(res) => res.root,
        other => panic!("unexpected poll {other:?}"),
    };
    job.arena().get(id).size
}

#[test]
fn simple_flex_medium_counts_match_general() {
    for count in [17, 24, 32, 48] {
        for column in [false, true] {
            let (t1, r1) = build_flex(count, column);
            let (t2, r2) = build_flex(count, column);
            assert_eq!(
                solve_once(t1, r1, false),
                solve_once(t2, r2, true),
                "parity mismatch count={count} column={column}"
            );
        }
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_simple_flex_medium_allocs() {
    for (label, count, column, iters) in [
        ("flex_row_24items", 24, false, 500),
        ("flex_col_32items", 32, true, 500),
    ] {
        let (tree, root) = build_flex(count, column);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(false));
        let warm = ConstraintSpace {
            available: [Available::Definite(px(900)), Available::MaxContent],
            ..Default::default()
        };
        job.start(root, warm, Solver::Flex).unwrap();
        let _ = job.step(&mut Budget::new(u32::MAX));

        let (_, allocs, bytes, ns) = measure(|| {
            let mut acc = 0i32;
            for i in 0..iters {
                let w = 800 + ((i % 16) as i32) * 10;
                let sp = ConstraintSpace {
                    available: [Available::Definite(px(w)), Available::MaxContent],
                    ..Default::default()
                };
                job.start(root, sp, Solver::Flex).unwrap();
                let id = match job.step(&mut Budget::new(u32::MAX)) {
                    Poll::Done(res) => res.root,
                    other => panic!("unexpected poll {other:?}"),
                };
                acc = acc.wrapping_add(job.arena().get(id).size.height.raw());
            }
            acc
        });
        println!(
            "BENCH {label}: iters={iters} total_us={:.1} per_iter_us={:.2} allocs/iter={:.2} bytes/iter={:.1}",
            ns as f64 / 1000.0,
            ns as f64 / iters as f64 / 1000.0,
            allocs as f64 / iters as f64,
            bytes as f64 / iters as f64,
        );
    }
}
