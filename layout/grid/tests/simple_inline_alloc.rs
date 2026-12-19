//! Allocation and wall-time benchmarks for cold simple CSS Grids.
use exact_layout::*;
use exact_layout_grid::register_grid;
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

fn build_grid(cols: usize, rows: usize) -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut grid = BoxStyle::default();
    grid.display = Display::Grid;
    grid.grid.columns = (0..cols)
        .map(|_| {
            GridTrackSize::MinMax(Box::new((
                GridTrackSize::Length(LengthValue::Px(0.0)),
                GridTrackSize::Fr(1.0),
            )))
        })
        .collect();
    grid.gap = [LengthValue::Px(6.0), LengthValue::Px(6.0)];
    grid.padding = [LengthValue::Px(8.0); 4];
    let root = tree.insert(None, grid);
    for i in 0..(cols * rows) {
        let mut cell = BoxStyle::default();
        cell.display = Display::Grid;
        cell.size[1] = LengthValue::Px(20.0 + (i % 4) as f32 * 4.0);
        cell.padding = [LengthValue::Px(4.0); 4];
        tree.insert(Some(root), cell);
    }
    (tree, root)
}

fn make_registry() -> SolverRegistry {
    let mut reg = SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("block")));
    register_grid(&mut reg);
    reg
}

fn run_grid(tree: SimpleTree, root: NodeKey, width: i32) -> LayoutSize {
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry());
    let sp = ConstraintSpace {
        available: [Available::Definite(px(width)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp, Solver::Grid).unwrap();
    let root_id = match job.step(&mut Budget::new(u32::MAX)) {
        Poll::Done(res) => res.root,
        other => panic!("unexpected poll {other:?}"),
    };
    job.arena().get(root_id).size
}

fn run_cold_grid_many(cols: usize, rows: usize, iters: usize) -> (usize, usize, u128) {
    let (tree, root) = build_grid(cols, rows);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry());
    // Warm one layout so internal pools/arena backing are allocated.
    let sp0 = ConstraintSpace {
        available: [Available::Definite(px(640)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp0, Solver::Grid).unwrap();
    let _ = job.step(&mut Budget::new(u32::MAX));

    let (_, allocs, bytes, ns) = measure(|| {
        let mut acc = 0i32;
        for i in 0..iters {
            let w = 600 + ((i % 16) as i32) * 8;
            let sp = ConstraintSpace {
                available: [Available::Definite(px(w)), Available::MaxContent],
                ..Default::default()
            };
            job.start(root, sp, Solver::Grid).unwrap();
            let id = match job.step(&mut Budget::new(u32::MAX)) {
                Poll::Done(res) => res.root,
                other => panic!("unexpected poll {other:?}"),
            };
            acc = acc.wrapping_add(job.arena().get(id).size.height.raw());
        }
        acc
    });
    (allocs, bytes, ns)
}

#[test]
fn simple_grid_small_and_large_parity() {
    for (cols, rows) in [(2, 2), (4, 2), (4, 4), (4, 32)] {
        let (t1, r1) = build_grid(cols, rows);
        let fast = run_grid(t1, r1, 640);
        // Disable cold inline dispatch by setting wrap/dense packing that matches same placement.
        let (mut t2, r2) = build_grid(cols, rows);
        let mut style = t2.style(r2).clone();
        style.grid_container.auto_flow.packing = GridPacking::Dense;
        t2.set_style(r2, style);
        let general = run_grid(t2, r2, 640);
        assert_eq!(fast, general, "parity mismatch for {cols}x{rows}");
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_simple_grid_cold_allocs() {
    for (label, cols, rows, iters) in [
        ("grid_2x2_4items", 2, 2, 500),
        ("grid_4x2_8items", 4, 2, 500),
        ("grid_4x4_16items", 4, 4, 500),
        ("grid_4x32_128items", 4, 32, 200),
    ] {
        let (allocs, bytes, ns) = run_cold_grid_many(cols, rows, iters);
        println!(
            "BENCH {label}: iters={iters} total_us={:.1} per_iter_us={:.2} allocs/iter={:.2} bytes/iter={:.1}",
            ns as f64 / 1000.0,
            ns as f64 / iters as f64 / 1000.0,
            allocs as f64 / iters as f64,
            bytes as f64 / iters as f64,
        );
    }
}
