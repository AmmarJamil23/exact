//! End-to-end post-unmount heap reclamation and remount parity for `CoreEngine`.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, ScrollMotion, StyledPlatform,
    Verdict, Viewport,
};
use exact_scene::Snapshot;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

struct ThreadAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
}

// SAFETY: forwards every call unchanged to the system allocator while updating thread-local counters.
unsafe impl GlobalAlloc for ThreadAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + layout.size() as isize));
            let _ = LIVE_ALLOCS.try_with(|a| a.set(a.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() - layout.size() as isize));
            let _ = LIVE_ALLOCS.try_with(|a| a.set(a.get() - 1));
        }
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = System.realloc(ptr, layout, new_size);
        if !next.is_null() {
            let delta = new_size as isize - layout.size() as isize;
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + delta));
        }
        next
    }
}

#[global_allocator]
static ALLOC: ThreadAlloc = ThreadAlloc;

fn live_stats() -> (isize, isize) {
    (LIVE_BYTES.with(Cell::get), LIVE_ALLOCS.with(Cell::get))
}

struct FixedPlatform;

impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new((chars as f32 * 8.0).max(24.0), 16.0, 12.0)
    }
}

fn host_inputs() -> HostInputs {
    HostInputs {
        viewport: Viewport {
            width: 1280.0,
            height: 800.0,
            font: 14.0,
        },
        platform: Box::new(FixedPlatform),
        column: exact_core_plan::StyleColumn::Web,
    }
}

fn settle(engine: &mut CoreEngine, snapshot: &mut Snapshot) {
    while let Some(rev) = engine.take_revision().unwrap() {
        snapshot.apply(&rev).expect("revision applies cleanly");
        let h = rev.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
    engine.forget_turns(u64::MAX);
}

fn find(engine: &mut CoreEngine, test_id: &str) -> u32 {
    match engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("missing testId {test_id}: {other:?}"),
    }
}

fn press(engine: &mut CoreEngine, snapshot: &mut Snapshot, test_id: &str) {
    let node = find(engine, test_id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.run(), Verdict::Idle);
    settle(engine, snapshot);
}

const APP_SOURCE: &str = r##"type RowItem = {
  id: number,
  colA: string,
  colB: string,
  body: string,
}

component App:
  state open = false
  state tick = 0
  state gen = 0
  derive rows = open ? range(700).map(i => RowItem(
    id=gen * 10000 + i,
    colA=`${i + 1}`,
    colB=`${i + 2}`,
    body=`row ${gen}:${i} payload text representing an expanded detail line`
  )) : []

  action openPanel:
    gen = gen + 1
    open = true

  action closePanel:
    open = false

  action bumpTick:
    tick = tick + 1

  view:
    row width=1280 height=800 background-color="#09090b":
      column width=220 padding=8 gap=4:
        row gap=4:
          button press=openPanel testId="open" padding=6:
            text "Open" color="#ffffff"
          button press=closePanel testId="close" padding=6:
            text "Close" color="#ffffff"
          button press=bumpTick testId="tick" padding=6:
            text `Tick ${tick}` color="#ffffff"
        for s in range(20) key=s:
          row padding=4 gap=6:
            text `Item ${s}` font-size=12 color="#e4e4e7"
            text `${tick}` font-size=11 color="#71717a"
      column flex-grow=1 padding=10 gap=8:
        text `Status gen=${gen} tick=${tick}` font-size=14 color="#f4f4f5"
        if open:
          scroll height=600 testId="panel_scroll":
            for item in rows key=item.id:
              row padding=4 gap=8 background-color="#18181b":
                text item.colA width=40 font-size=12 color="#71717a"
                text item.colB width=40 font-size=12 color="#71717a"
                text item.body font-size=12 color="#d4d4d8"
"##;

#[test]
fn unmount_reclaims_engine_and_publisher_heap_with_remount_parity() {
    let plan = Rc::new(contract::compile(APP_SOURCE).expect("compile app"));
    let mut engine = CoreEngine::new(&plan, 1, host_inputs()).expect("new engine");
    engine.open("/").expect("open");
    let mut snapshot = Snapshot::default();
    settle(&mut engine, &mut snapshot);
    let cold_nodes = snapshot.tables().items.len();
    let (cold_bytes, cold_allocs) = live_stats();

    let mut idle_retained = Vec::new();
    for cycle in 0..3 {
        press(&mut engine, &mut snapshot, "open");
        let mounted_nodes = snapshot.tables().items.len();
        assert!(
            mounted_nodes > cold_nodes + 2_500,
            "expected > 2,500 burst nodes mounted, got {mounted_nodes} vs cold {cold_nodes}"
        );
        let (peak_bytes, peak_allocs) = live_stats();
        let peak_byte_growth = peak_bytes - cold_bytes;
        let peak_alloc_growth = peak_allocs - cold_allocs;

        if cycle == 0 {
            let scroll = find(&mut engine, "panel_scroll");
            assert_eq!(
                engine.post(Event::Scroll {
                    node: scroll,
                    motion: ScrollMotion::By(240.0),
                    position: None,
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            settle(&mut engine, &mut snapshot);
        }

        press(&mut engine, &mut snapshot, "close");
        assert_eq!(snapshot.tables().items.len(), cold_nodes);
        press(&mut engine, &mut snapshot, "tick");

        let (idle_bytes, idle_allocs) = live_stats();
        let retained_bytes = idle_bytes - cold_bytes;
        let retained_allocs = idle_allocs - cold_allocs;

        // Post-unmount live retention stays well below 15% of peak burst growth and below 8% of peak allocs.
        assert!(
            retained_bytes * 100 < peak_byte_growth * 15,
            "cycle {cycle}: retained {retained_bytes} B above cold idle (peak growth {peak_byte_growth} B)"
        );
        assert!(
            retained_allocs * 100 < peak_alloc_growth * 8,
            "cycle {cycle}: retained {retained_allocs} allocs above cold idle (peak growth {peak_alloc_growth} allocs)"
        );
        idle_retained.push((retained_bytes, retained_allocs));
    }

    // Cycle 3 must not retain unboundedly more than Cycle 2 (no Publisher/Pool accumulation).
    assert!(
        (idle_retained[2].0 - idle_retained[1].0).abs() <= 65_536,
        "retained bytes crept across cycles: {idle_retained:?}"
    );
    assert!(
        (idle_retained[2].1 - idle_retained[1].1).abs() <= 32,
        "retained allocs crept across cycles: {idle_retained:?}"
    );

    // Remount after 3 full reclamation cycles must match a cold engine in the same logical state.
    press(&mut engine, &mut snapshot, "open");
    let mut fresh = CoreEngine::new(&plan, 1, host_inputs()).expect("fresh engine");
    fresh.open("/").expect("open fresh");
    let mut fresh_snap = Snapshot::default();
    settle(&mut fresh, &mut fresh_snap);
    for _ in 0..3 {
        press(&mut fresh, &mut fresh_snap, "open");
        press(&mut fresh, &mut fresh_snap, "close");
        press(&mut fresh, &mut fresh_snap, "tick");
    }
    press(&mut fresh, &mut fresh_snap, "open");

    let cur_tables = snapshot.tables();
    let fresh_tables = fresh_snap.tables();
    assert_eq!(cur_tables.items.len(), fresh_tables.items.len());
    assert_eq!(cur_tables.sides.texts.len(), fresh_tables.sides.texts.len());
    let mut cur_texts: Vec<&str> = cur_tables
        .sides
        .texts
        .values()
        .map(|(_, s)| s.as_str())
        .collect();
    let mut fresh_texts: Vec<&str> = fresh_tables
        .sides
        .texts
        .values()
        .map(|(_, s)| s.as_str())
        .collect();
    cur_texts.sort_unstable();
    fresh_texts.sort_unstable();
    assert_eq!(cur_texts, fresh_texts);
}
