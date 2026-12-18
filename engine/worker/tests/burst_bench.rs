//! Paired AB/BA release benchmark harness for 25-reply burst delivery and hover+scroll coalescing.
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{
    scroll_observation, Acknowledgement, Engine, Event, FailureKind, Metrics, Reply, Revision,
    StyledPlatform, Viewport,
};
use exact_engine_worker::Worker;
use exact_scene::{Snapshot, Target};
use std::collections::VecDeque;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct GridMeasure {
    gate: Option<Arc<Mutex<()>>>,
}
impl StyledPlatform for GridMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        if let Some(g) = &self.gate {
            let _hold = g.lock().unwrap();
        }
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        let advance = size * 0.55;
        let wrap = ((width / advance).floor() as usize).max(1);
        let (mut widest, mut lines) = (0, 0);
        for line in text.split('\n') {
            let n = line.chars().count();
            widest = widest.max(n.min(wrap));
            lines += n.max(1).div_ceil(wrap);
        }
        Metrics::new(
            (advance * widest as f32).min(width),
            size * 1.25 * lines as f32,
            size * 0.8,
        )
    }
}

fn multi_section_source(sections: usize) -> String {
    let mut src = String::from(
        "type Row = { id: string, title: string, preview: string, badge: string }\n\
         type Section = { title: string, count: number, rows: Row[] }\n",
    );
    for i in 0..sections {
        src.push_str(&format!(
            "source sec{i}() -> Section:\n  url \"https://api.example/sections/{i}\"\n"
        ));
    }
    src.push_str(
        "component App:\n  state scroll_y = 0\n  action onScroll(x: number, y: number, e: ScrollEvent):\n    scroll_y = y\n",
    );
    for i in 0..sections {
        src.push_str(&format!(
            "  resource s{i} = sec{i}() as shape Section else empty()\n"
        ));
    }
    let mut sum_expr = String::new();
    for i in 0..sections {
        if i > 0 {
            sum_expr.push_str(" + ");
        }
        sum_expr.push_str(&format!("s{i}.count"));
    }
    src.push_str(&format!("  derive total = {sum_expr}\n"));
    src.push_str(
        "  view:\n    scroll width=\"100%\" height=800 scroll=onScroll:\n      column padding=16 gap=12 width=\"100%\":\n        text `total:${total} scroll:${scroll_y}` font-size=13 font-weight=600\n",
    );
    for i in 0..sections {
        src.push_str(&format!(
            "        column padding=10 gap=6 width=\"100%\" border-width=1 border-radius=8:\n\
             \x20         row gap=8 width=\"100%\":\n\
             \x20           text s{i}.title font-size=15 font-weight=600\n\
             \x20           text (failed(s{i}) ? `error:{i}` : `${{s{i}.count}} rows`) font-size=12\n\
             \x20         for item in s{i}.rows key=item.id:\n\
             \x20           column padding=6 gap=2 width=\"100%\":\n\
             \x20             row gap=6 width=\"100%\":\n\
             \x20               text item.title font-size=13 font-weight=500\n\
             \x20               text item.badge font-size=11\n\
             \x20             text item.preview font-size=12\n"
        ));
    }
    src
}

fn section_reply(i: usize) -> Reply {
    if i == 12 {
        Reply::Failed {
            kind: FailureKind::Timeout,
            message: "upstream timeout".into(),
        }
    } else {
        let mut rows = String::from("[");
        for r in 0..12 {
            if r > 0 {
                rows.push(',');
            }
            rows.push_str(&format!(
                r#"{{"id":"s{i}-r{r}","title":"Section {i} Item {r}","preview":"Multi-line summary preview for item {r} inside workspace section {i} with rich detail text.","badge":"active"}}"#
            ));
        }
        rows.push(']');
        Reply::Response {
            status: 200,
            headers: vec![],
            body: format!(r#"{{"title":"Section {i} Overview","count":12,"rows":{rows}}}"#)
                .into_bytes(),
        }
    }
}

fn receipt(rev: &Revision) -> Acknowledgement {
    let h = &rev.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

fn scroll_event(
    session: u64,
    generation: u32,
    target: Target,
    offset: f64,
    max_offset: f64,
) -> Event {
    let (record, value) =
        scroll_observation(session, generation, target, offset, max_offset, false);
    Event::Observed { record, value }
}

fn verify_final_scene(snap: &Snapshot) {
    let texts: Vec<String> = snap
        .all_reading_order()
        .into_iter()
        .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
        .collect();
    assert!(texts.iter().any(|t| t == "Section 0 Overview"));
    assert!(texts.iter().any(|t| t == "error:12"));
    assert!(texts.iter().any(|t| t == "Section 24 Overview"));
    assert!(texts.iter().any(|t| t == "Section 24 Item 11"));
}

/// Measures a 25-reply queued burst delivered atomically via `deliver_pending` into `Worker<CoreEngine>`
/// after an active scroll (AppKit post-scroll state), draining and acknowledging every wake.
fn run_worker_queued_burst(source: &str, count: usize) -> (f64, u64) {
    let (wake_tx, wake_rx) = channel();
    let src_w = source.to_owned();

    let worker = Worker::start(
        64,
        move || {
            let plan = contract::compile(&src_w).unwrap();
            let mut inner = CoreEngine::new(
                &plan,
                1,
                HostInputs {
                    viewport: Viewport {
                        width: 1200.0,
                        height: 800.0,
                        font: 15.0,
                    },
                    platform: Box::new(GridMeasure { gate: None }),
                    column: exact_kernel_style::style::metrics::Column::Web,
                },
            )
            .unwrap();
            inner.open("/").unwrap();
            inner
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&init_rev).unwrap();
    let work = boot.work;
    assert_eq!(work.len(), count);
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    // Prime AppKit's active_scroll state and acknowledge it cleanly.
    let scroll_node = init_rev
        .nodes
        .iter()
        .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
        .expect("scroll node");
    let scroll_target = Target::new(
        init_rev.header.revision,
        scroll_node.node,
        scroll_node.generation,
    );
    worker
        .post_scroll_or_wake(scroll_event(
            init_rev.header.session,
            init_rev.header.generation,
            scroll_target,
            12.0,
            1200.0,
        ))
        .unwrap();
    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let srev = worker.drain().revision.unwrap().expect("scroll revision");
    snap.apply(&srev).unwrap();
    let start_rev = srev.header.revision;
    worker.acknowledge(receipt(&srev)).unwrap();
    // Wait briefly for ack to finish without sending Call::Turns (which clears active_scroll).
    while !worker.is_settled() {
        std::thread::yield_now();
    }
    while wake_rx.try_recv().is_ok() {}

    let mut pending: VecDeque<_> = work
        .into_iter()
        .enumerate()
        .map(|(i, w)| (w.capability, section_reply(i)))
        .collect();

    let start = Instant::now();
    worker.deliver_pending(&mut pending).unwrap();
    assert!(pending.is_empty());

    let last_rev = loop {
        wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let drained = worker.drain();
        if let Some(rev) = drained.revision.unwrap() {
            let rev_num = rev.header.revision;
            snap.apply(&rev).unwrap();
            worker.acknowledge(receipt(&rev)).unwrap();
            if snap.all_reading_order().into_iter().any(|id| {
                snap.row::<exact_scene::Text>(id)
                    .is_some_and(|(_, s)| s == "Section 24 Overview")
            }) {
                break rev_num;
            }
        }
    };
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    verify_final_scene(&snap);
    (elapsed_ms, last_rev - start_rev)
}

#[cfg(exact_native)]
fn run_hover_scroll_burst(source: &str, rows: usize) -> usize {
    let gate = Arc::new(Mutex::new(()));
    let gate_w = gate.clone();
    let (wake_tx, wake_rx) = channel();
    let src_w = source.to_owned();

    let worker = Worker::start(
        64,
        move || {
            let plan = contract::compile(&src_w).unwrap();
            let mut inner = CoreEngine::new(
                &plan,
                2,
                HostInputs {
                    viewport: Viewport {
                        width: 1200.0,
                        height: 800.0,
                        font: 15.0,
                    },
                    platform: Box::new(GridMeasure { gate: Some(gate_w) }),
                    column: exact_kernel_style::style::metrics::Column::Web,
                },
            )
            .unwrap();
            inner.open("/").unwrap();
            inner
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    let scroll_node = init_rev
        .nodes
        .iter()
        .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
        .expect("scroll node");
    let scroll_target = Target::new(
        init_rev.header.revision,
        scroll_node.node,
        scroll_node.generation,
    );

    // Hold the measure gate during a resize so the worker stays busy while 90 events arrive.
    let hold = gate.lock().unwrap();
    worker
        .resize(Viewport {
            width: 1210.0,
            height: 800.0,
            font: 15.0,
        })
        .unwrap();
    while worker.is_settled() {
        std::thread::yield_now();
    }

    let mut queue_full = 0usize;
    for step in 0..rows {
        let prev = 100 + step as u32;
        let next = 101 + step as u32;
        let leave = Event::Shown {
            revision: init_rev.header.revision,
            generation: init_rev.header.generation,
            input: Box::new(Event::Native {
                target: Target::new(init_rev.header.revision, prev, 1),
                kind: exact_scene::NativeEvent::HoverLeave,
                request: 0,
                value: String::new(),
            }),
        };
        let enter = Event::Shown {
            revision: init_rev.header.revision,
            generation: init_rev.header.generation,
            input: Box::new(Event::Native {
                target: Target::new(init_rev.header.revision, next, 1),
                kind: exact_scene::NativeEvent::HoverEnter,
                request: 0,
                value: String::new(),
            }),
        };
        let sc = scroll_event(
            init_rev.header.session,
            init_rev.header.generation,
            scroll_target,
            ((step + 1) * 24) as f64,
            1200.0,
        );
        if worker.post_pointer_coalesced(leave).is_err() {
            queue_full += 1;
        }
        if worker.post_pointer_coalesced(enter).is_err() {
            queue_full += 1;
        }
        if worker.post_scroll_or_wake(sc).is_err() {
            queue_full += 1;
        }
    }
    drop(hold);
    worker.turns(0).unwrap();
    queue_full
}

#[test]
#[ignore = "release AB/BA burst benchmark"]
fn bench_25_reply_burst_and_hover_scroll() {
    let sections = 25;
    let source = multi_section_source(sections);
    // Warmup
    let _ = run_worker_queued_burst(&source, sections);

    let trials = 11;
    let mut times = Vec::with_capacity(trials);
    let mut projs = Vec::with_capacity(trials);
    for _ in 0..trials {
        let (ms, proj) = run_worker_queued_burst(&source, sections);
        times.push(ms);
        projs.push(proj);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    projs.sort();

    #[cfg(exact_native)]
    let queue_full_90 = run_hover_scroll_burst(&source, 30);
    #[cfg(not(exact_native))]
    let queue_full_90 = 0usize;

    let mid = trials / 2;
    println!(
        "BENCH_RESULT median_ms={:.3} min_ms={:.3} max_ms={:.3} projections={} queue_full_90={}",
        times[mid],
        times[0],
        times[trials - 1],
        projs[mid],
        queue_full_90
    );
}
