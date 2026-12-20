//! Allocation and wall-time benchmarks for `Prepared` and `Preparation`.
use exact_layout::*;
use exact_text::{
    items::Items,
    lines::{Preparation, Prepared, Settings},
};
use std::rc::Rc;
use std::task::Poll;

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

#[test]
fn measuring_more_cached_runs_does_not_allocate_per_run() {
    let cost = |text: &str, runs| {
        let settings = Settings {
            width: LayoutUnit::from_raw(2000 * 64),
            ..Default::default()
        };
        let p = Prepared::new(
            &Items::plain(text),
            &[TextStyle::default()],
            settings,
            &mut DeterministicShaper::default(),
        )
        .unwrap();
        assert_eq!(p.runs.len(), runs);
        let (line, allocations, bytes, _) = measure(|| {
            p.next_line_fast(&mut Default::default(), p.offer())
                .unwrap()
        });
        assert!(line.is_exact());
        assert_eq!(line.into_inner().bytes, (0, text.len()));
        (allocations, bytes)
    };
    // Both queries build the same empty vertical alignment table.
    let single = cost(&"a".repeat(20), 1);
    assert_eq!(cost(&"a語".repeat(10), 20), single);
    assert!(single.0 <= 1);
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
    assert!(
        allocs <= 26 * lines.len(),
        "{allocs} allocations for synchronous text"
    );
    assert!(
        s_allocs <= 26 * lines.len(),
        "{s_allocs} allocations for scheduled text"
    );
}
