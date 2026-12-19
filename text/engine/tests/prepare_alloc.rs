//! Allocation and wall-time benchmarks for `Prepared` and `Preparation`.
use exact_layout::*;
use exact_text::{
    items::Items,
    lines::{Preparation, Prepared, Settings},
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Poll;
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

#[test]
fn scheduled_and_sync_preparation_match_on_plain_and_pre_lines() {
    let styles = [TextStyle::default()];
    let mut shaper = DeterministicShaper::default();
    let settings = Settings {
        width: LayoutUnit::from_f64(240.0, Rounding::Trunc).unwrap(),
        ..Default::default()
    };
    for sample in [
        "    pub fn resolve_border_axis(value: LengthValue, basis: Option<U>) -> Option<U> {",
        "The quick brown fox jumps over the lazy dog while scrolling through a transcript.",
        "line one\nline two\nline three",
    ] {
        let items = Items::plain(sample);
        let sync_p = Prepared::new(&items, &styles, settings.clone(), &mut shaper).unwrap();
        let sync_lines = sync_p.layout(&mut shaper, None);

        let arena = FragmentArena::default();
        let mut sched_items = Preparation::<DeterministicShaper>::collect_items(arena.clone());
        sched_items.push_text(sample, 0, 0);
        let mut prep = Preparation::new(
            sched_items,
            Rc::new(styles.to_vec()),
            settings.clone(),
            DeterministicShaper::default(),
            Some(settings.width),
            &CalcTable::default(),
            None,
            arena,
        )
        .unwrap();
        let (sched_p, mut sched_shaper) = loop {
            match prep.step(&mut Budget::new(u32::MAX)) {
                Poll::Ready(res) => break res.unwrap(),
                Poll::Pending => {}
            }
        };
        let sched_lines = sched_p.layout(&mut sched_shaper, None);
        assert_eq!(sync_lines, sched_lines);
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_text_engine_prepare_allocs() {
    let lines: Vec<Items> = (0..200)
        .map(|i| {
            Items::plain(&format!(
                "    let entry_{i} = resolve_item(node_{i}, width, height, padding, margin);"
            ))
        })
        .collect();
    let styles = [TextStyle::default()];
    let settings = Settings {
        width: LayoutUnit::from_f64(320.0, Rounding::Trunc).unwrap(),
        ..Default::default()
    };
    let mut shaper = DeterministicShaper::default();
    for items in &lines[..4] {
        let _ = Prepared::new(items, &styles, settings.clone(), &mut shaper).unwrap();
    }

    let (_, allocs, bytes, ns) = measure(|| {
        let mut total_breaks = 0usize;
        for items in &lines {
            let p = Prepared::new(items, &styles, settings.clone(), &mut shaper).unwrap();
            total_breaks += p.breaks.len();
        }
        total_breaks
    });
    println!(
        "BENCH text_prepare_sync_200: total_us={:.1} per_line_us={:.2} allocs/line={:.2} bytes/line={:.1}",
        ns as f64 / 1000.0,
        ns as f64 / lines.len() as f64 / 1000.0,
        allocs as f64 / lines.len() as f64,
        bytes as f64 / lines.len() as f64,
    );

    let rc_styles = Rc::new(styles.to_vec());
    let calc = CalcTable::default();
    let raw_lines: Vec<String> = (0..200)
        .map(|i| {
            format!("    let entry_{i} = resolve_item(node_{i}, width, height, padding, margin);")
        })
        .collect();
    let (_, s_allocs, s_bytes, s_ns) = measure(|| {
        let arena = FragmentArena::default();
        let mut shaper = DeterministicShaper::default();
        let mut total = 0usize;
        for s in &raw_lines {
            let mut items = Preparation::<DeterministicShaper>::collect_items(arena.clone());
            items.push_text(s, 0, 0);
            let mut prep = Preparation::new(
                items,
                rc_styles.clone(),
                settings.clone(),
                shaper,
                Some(settings.width),
                &calc,
                None,
                arena.clone(),
            )
            .unwrap();
            let (p, ret) = loop {
                match prep.step(&mut Budget::new(u32::MAX)) {
                    Poll::Ready(res) => break res.unwrap(),
                    Poll::Pending => {}
                }
            };
            shaper = ret;
            total += p.breaks.len();
        }
        total
    });
    println!(
        "BENCH text_prepare_sched_200: total_us={:.1} per_line_us={:.2} allocs/line={:.2} bytes/line={:.1}",
        s_ns as f64 / 1000.0,
        s_ns as f64 / raw_lines.len() as f64 / 1000.0,
        s_allocs as f64 / raw_lines.len() as f64,
        s_bytes as f64 / raw_lines.len() as f64,
    );
}
