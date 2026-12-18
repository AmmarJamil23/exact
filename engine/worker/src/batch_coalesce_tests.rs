//! Regression tests for batched `Deliver` draining, FIFO input barriers, and hover/scroll coalescing.
use super::*;
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{Acknowledgement, Metrics, StyledPlatform};
use exact_scene::{Snapshot, Target};
use std::sync::atomic::{AtomicUsize, Ordering};

struct FixedMeasure;
impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        let advance = size / 2.;
        let wrap = ((width / advance).floor() as usize).max(1);
        let (mut widest, mut lines) = (0, 0);
        for line in text.split('\n') {
            let n = line.chars().count();
            widest = widest.max(n.min(wrap));
            lines += n.max(1).div_ceil(wrap);
        }
        Metrics::new(
            (advance * widest as f32).min(width),
            size * lines as f32,
            size - size / 4.,
        )
    }
}

fn make_core(source: &str, id: u64) -> CoreEngine {
    let plan = contract::compile(source).expect("compile plan");
    let host = HostInputs {
        viewport: Viewport {
            width: 960.0,
            height: 720.0,
            font: 15.0,
        },
        platform: Box::new(FixedMeasure),
        column: exact_kernel_style::style::metrics::Column::Web,
    };
    CoreEngine::new(&plan, id, host).expect("core engine")
}

/// Generates a realistic multi-section Contract source with `count` async resources,
/// one failing resource (index 10), and one follow-up resource gated on index 5.
fn multi_section_source(count: usize) -> String {
    let mut src = String::from(
        "type Section = { title: string, detail: string, count: number }\n\
         type Follow = { note: string }\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "source fetch{i}() -> Section:\n  url \"https://api.example/section/{i}\"\n"
        ));
    }
    src.push_str(
        "source fetchFollow(tag: string) -> Follow:\n  url \"https://api.example/follow/{tag}\"\ncomponent App:\n  state captured = \"\"\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "  resource s{i} = fetch{i}() as shape Section else empty()\n"
        ));
    }
    src.push_str(
        "  resource follow = fetchFollow(s5.title) when s5.count > 0 as shape Follow else empty()\n  action capture:\n    captured = `${s0.count}:${s11.count}:${s12.count}:${s24.count}`\n  view:\n    scroll width=\"100%\" height=720:\n      column padding=12 gap=8:\n        button \"Capture\" press=capture testId=\"capture\"\n        text `captured:${captured}` testId=\"captured\"\n        text `follow:${follow.note}` testId=\"follow\"\n",
    );
    for i in 0..count {
        src.push_str(&format!(
            "        column padding=8 gap=4:\n          text `${{s{i}.title}} (#${{s{i}.count}})`\n          text s{i}.detail\n          text (failed(s{i}) ? `err:{i}` : \"ok\")\n"
        ));
    }
    src
}

fn section_reply(i: usize) -> Reply {
    if i == 10 {
        Reply::Failed {
            kind: FailureKind::Network,
            message: "offline-10".into(),
        }
    } else {
        Reply::Response {
            status: 200,
            headers: vec![],
            body: format!(
                r#"{{"title":"Section {i}","detail":"Loaded row details for card {i}","count":{}}}"#,
                i + 1
            )
            .into_bytes(),
        }
    }
}

struct CountingCore {
    inner: CoreEngine,
    projections: Arc<AtomicUsize>,
    deliveries: Arc<AtomicUsize>,
    gate_enter: Option<mpsc::Sender<()>>,
    gate_release: Option<Receiver<()>>,
}

impl Engine for CountingCore {
    type Capability = <CoreEngine as Engine>::Capability;
    fn info(c: &Self::Capability) -> CapabilityInfo {
        <CoreEngine as Engine>::info(c)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.inner.post(event)
    }
    fn run(&mut self) -> Verdict {
        if let Some(enter) = self.gate_enter.take() {
            let _ = enter.send(());
            if let Some(release) = self.gate_release.take() {
                let _ = release.recv();
            }
        }
        self.inner.run()
    }
    fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
        self.inner.sync(q)
    }
    fn deliver(&mut self, c: &Self::Capability, r: Reply) -> Verdict {
        self.deliveries.fetch_add(1, Ordering::SeqCst);
        self.inner.deliver(c, r)
    }
    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.inner.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.inner.take_cancelled()
    }
    fn resize(&mut self, v: Viewport) -> Verdict {
        self.inner.resize(v)
    }
    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.inner.acknowledge(a)
    }
    fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        self.inner.refuse(a)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.projections.fetch_add(1, Ordering::SeqCst);
        self.inner.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.inner.open(url)
    }
    fn url(&self) -> String {
        self.inner.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.inner.turns(from)
    }
}

fn receipt(rev: &Revision) -> Acknowledgement {
    let h = &rev.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

#[test]
fn burst_of_26_queued_deliveries_projects_once_and_matches_serial_scene() {
    let count = 26;
    let plan = multi_section_source(count);

    // Reference: serial delivery directly into CoreEngine.
    let mut reference = make_core(&plan, 42);
    reference.open("/").unwrap();
    let ref_init = reference.take_revision().unwrap().unwrap();
    let mut ref_snap = Snapshot::default();
    ref_snap.apply(&ref_init).unwrap();
    reference.acknowledge(receipt(&ref_init));
    let ref_work = reference.take_work();
    assert_eq!(ref_work.len(), count);
    let mut ref_followups = Vec::new();
    for (i, w) in ref_work.iter().enumerate() {
        assert_eq!(
            reference.deliver(&w.capability, section_reply(i)),
            Verdict::Accepted
        );
        ref_followups.extend(reference.take_work());
    }
    let ref_final = reference.take_revision().unwrap().unwrap();
    ref_snap.apply(&ref_final).unwrap();
    assert_eq!(ref_followups.len(), 1, "expected 1 follow-up request");
    assert!(
        ref_followups[0].url.contains("/follow/Section%205")
            || ref_followups[0].url.contains("/follow/Section")
    );

    // Batched worker delivery (including after an active scroll on AppKit!).
    let projections = Arc::new(AtomicUsize::new(0));
    let deliveries = Arc::new(AtomicUsize::new(0));
    let (enter_tx, enter_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (wake_tx, wake_rx) = channel();
    let plan_w = plan.clone();
    let proj_w = projections.clone();
    let deliv_w = deliveries.clone();
    let worker = Worker::start(
        64,
        move || {
            let mut inner = make_core(&plan_w, 42);
            inner.open("/").unwrap();
            CountingCore {
                inner,
                projections: proj_w,
                deliveries: deliv_w,
                gate_enter: Some(enter_tx),
                gate_release: Some(release_rx),
            }
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    let mut worker_snap = Snapshot::default();
    worker_snap.apply(&init_rev).unwrap();
    let initial_work = boot.work;
    assert_eq!(initial_work.len(), count);
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    // Activate scroll tracking before the burst so AppKit's motion path is exercised too.
    let scroll_node = init_rev
        .nodes
        .iter()
        .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
        .unwrap();
    let scroll_target = Target::new(
        init_rev.header.revision,
        scroll_node.node,
        scroll_node.generation,
    );
    let (rec, val) = scroll_observation(
        init_rev.header.session,
        init_rev.header.generation,
        scroll_target,
        10.0,
        400.0,
        false,
    );
    // The gate pauses on this first `run()` call so all 26 Deliver items queue together.
    worker
        .post_scroll_or_wake(Event::Observed {
            record: rec,
            value: val,
        })
        .unwrap();
    enter_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let _ = worker.drain();
    while wake_rx.try_recv().is_ok() {}
    projections.store(0, Ordering::SeqCst);
    deliveries.store(0, Ordering::SeqCst);

    let mut pending: VecDeque<_> = initial_work
        .into_iter()
        .enumerate()
        .map(|(i, w)| (w.capability, section_reply(i)))
        .collect();
    worker.deliver_pending(&mut pending).unwrap();
    assert!(
        pending.is_empty(),
        "all 26 replies must fit in the worker queue"
    );

    release_tx.send(()).unwrap();
    worker.turns(0).unwrap();

    let mut followups = Vec::new();
    let mut verdict_count = 0usize;
    let mut final_rev = None;
    let drained = worker.drain();
    followups.extend(drained.work);
    verdict_count += drained
        .notifications
        .iter()
        .filter(|n| {
            matches!(
                n,
                Notification::Verdict {
                    verdict: Verdict::Accepted,
                    ..
                }
            )
        })
        .count();
    if let Some(r) = drained.revision.unwrap() {
        final_rev = Some(r);
    }
    let rev = final_rev.expect("batched deliveries must publish a revision");
    worker_snap.apply(&rev).unwrap();

    assert_eq!(deliveries.load(Ordering::SeqCst), count);
    // 1 projection for the scroll turn (on AppKit continuous mode) + 1 for the entire 26-reply batch,
    // OR 1 total on non-AppKit! Crucially NEVER 26 projections!
    let proj_count = projections.load(Ordering::SeqCst);
    assert!(
        proj_count <= if cfg!(exact_host_appkit) { 2 } else { 1 },
        "expected 1 projection for the 26-reply batch (not 26), got {proj_count}"
    );
    assert_eq!(
        verdict_count,
        count + 1,
        "all 26 delivery verdicts + scroll verdict"
    );
    assert_eq!(
        followups.len(),
        1,
        "follow-up request from reply #5 must be preserved"
    );
    assert_eq!(followups[0].url, ref_followups[0].url);
    assert_eq!(
        worker_snap.tables(),
        ref_snap.tables(),
        "batched delivery scene tables must be bit-identical to serial delivery"
    );
}

#[test]
fn burst_of_26_queued_deliveries_alone_runs_exactly_one_projection() {
    let count = 26;
    let plan = multi_section_source(count);
    let projections = Arc::new(AtomicUsize::new(0));
    let deliveries = Arc::new(AtomicUsize::new(0));
    let (enter_tx, enter_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (wake_tx, wake_rx) = channel();
    let plan_w = plan.clone();
    let proj_w = projections.clone();
    let deliv_w = deliveries.clone();
    let worker = Worker::start(
        64,
        move || {
            let mut inner = make_core(&plan_w, 43);
            inner.open("/").unwrap();
            CountingCore {
                inner,
                projections: proj_w,
                deliveries: deliv_w,
                gate_enter: Some(enter_tx),
                gate_release: Some(release_rx),
            }
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    let initial_work = boot.work;
    assert_eq!(initial_work.len(), count);
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    // Pause on a no-op Back event so all 26 Deliver items queue before draining.
    worker.post(Event::Back).unwrap();
    enter_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    projections.store(0, Ordering::SeqCst);
    deliveries.store(0, Ordering::SeqCst);

    let mut pending: VecDeque<_> = initial_work
        .into_iter()
        .enumerate()
        .map(|(i, w)| (w.capability, section_reply(i)))
        .collect();
    worker.deliver_pending(&mut pending).unwrap();
    assert!(pending.is_empty());

    release_tx.send(()).unwrap();
    worker.turns(0).unwrap();
    let drained = worker.drain();
    assert!(drained.revision.unwrap().is_some());
    assert_eq!(deliveries.load(Ordering::SeqCst), count);
    assert_eq!(
        projections.load(Ordering::SeqCst),
        1,
        "26 queued Deliver items must trigger exactly 1 projection"
    );
}

#[test]
fn fifo_barrier_preserves_order_when_press_sits_between_deliveries() {
    let count = 25;
    let plan = multi_section_source(count);
    let projections = Arc::new(AtomicUsize::new(0));
    let deliveries = Arc::new(AtomicUsize::new(0));
    let (enter_tx, enter_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (wake_tx, wake_rx) = channel();
    let plan_w = plan.clone();
    let proj_w = projections.clone();
    let deliv_w = deliveries.clone();
    let worker = Worker::start(
        64,
        move || {
            let mut inner = make_core(&plan_w, 44);
            inner.open("/").unwrap();
            CountingCore {
                inner,
                projections: proj_w,
                deliveries: deliv_w,
                gate_enter: Some(enter_tx),
                gate_release: Some(release_rx),
            }
        },
        move || {
            let _ = wake_tx.send(());
        },
    )
    .unwrap();

    wake_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let boot = worker.drain();
    let init_rev = boot.revision.unwrap().unwrap();
    let initial_work = boot.work;
    assert_eq!(initial_work.len(), count);
    let button = init_rev
        .nodes
        .iter()
        .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
        .expect("capture button")
        .node;
    worker.acknowledge(receipt(&init_rev)).unwrap();
    worker.turns(0).unwrap();

    // Hold worker so [Deliver(0..12), Press(capture), Deliver(12..25)] all sit in queue together.
    worker.post(Event::Back).unwrap();
    enter_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    for i in 0..12 {
        worker
            .deliver(initial_work[i].capability.clone(), section_reply(i))
            .unwrap();
    }
    worker.post(Event::Press { node: button }).unwrap();
    for i in 12..count {
        worker
            .deliver(initial_work[i].capability.clone(), section_reply(i))
            .unwrap();
    }

    release_tx.send(()).unwrap();
    worker.turns(0).unwrap();
    let rev = worker.drain().revision.unwrap().expect("final revision");
    let mut snap = Snapshot::default();
    snap.apply(&init_rev).unwrap();
    snap.apply(&rev).unwrap();

    // `capture` reads `${s0.count}:${s11.count}:${s12.count}:${s24.count}`.
    // Since Press sat strictly between 0..12 and 12..25: s0=1, s11=12, s12=0, s24=0!
    let texts: Vec<String> = snap
        .all_reading_order()
        .into_iter()
        .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
        .collect();
    assert!(
        texts.iter().any(|t| t == "captured:1:12:0:0"),
        "Press must run strictly after deliveries 0..12 and before 12..25, got texts: {:?}",
        &texts[..texts.len().min(6)]
    );
    assert!(
        texts.iter().any(|t| t == "Section 24 (#25)"),
        "deliveries after Press must also settle"
    );
}

#[cfg(exact_native)]
fn hover_event(node: u32, kind: exact_scene::NativeEvent) -> Event {
    Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Native {
            target: Target::new(4, node, 1),
            kind,
            request: 0,
            value: String::new(),
        }),
    }
}

#[cfg(exact_native)]
#[test]
fn hover_and_scroll_burst_of_90_events_produces_zero_queue_full_and_preserves_barriers() {
    use exact_scene::NativeEvent::{HoverEnter, HoverLeave};

    // Even with a tight capacity of 16, 90 interleaved hover+scroll events must never trip QueueFull.
    let h = harness(16, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();

    let mut queue_full = 0usize;
    // Simulate rapid 120 Hz discrete wheel scrolling across 30 interactive rows (row 100 -> 130).
    for step in 0..30u32 {
        let prev = 100 + step;
        let next = 101 + step;
        if h.worker
            .post_pointer_coalesced(hover_event(prev, HoverLeave))
            == Err(Verdict::QueueFull)
        {
            queue_full += 1;
        }
        if h.worker
            .post_pointer_coalesced(hover_event(next, HoverEnter))
            == Err(Verdict::QueueFull)
        {
            queue_full += 1;
        }
        if h.worker
            .post_scroll_or_wake(motion(1, 4, f64::from((step + 1) * 32)))
            == Err(Verdict::QueueFull)
        {
            queue_full += 1;
        }
    }
    assert_eq!(
        queue_full, 0,
        "90-event hover+scroll burst must never hit QueueFull"
    );

    // A Press barrier and a Key barrier must NOT be crossed by subsequent hover/scroll events.
    let press = Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Press { node: 130 }),
    };
    let key = Event::Shown {
        revision: 4,
        generation: 1,
        input: Box::new(Event::Native {
            target: Target::new(4, 130, 1),
            kind: exact_scene::NativeEvent::Key,
            request: 0,
            value: "Enter".into(),
        }),
    };
    h.worker.post_pointer_coalesced(press.clone()).unwrap();
    h.worker
        .post_pointer_coalesced(hover_event(130, HoverLeave))
        .unwrap();
    h.worker.post_pointer_coalesced(key.clone()).unwrap();
    h.worker.post_scroll_or_wake(motion(1, 4, 1024.0)).unwrap();

    h.release.send(()).unwrap();
    barrier(&h.worker);

    let log: Vec<String> = h.log.try_iter().collect();
    let expected = vec![
        "Back".to_string(),
        format!("{:?}", hover_event(100, HoverLeave)),
        format!("{:?}", motion(1, 4, 960.0)),
        format!("{:?}", hover_event(130, HoverEnter)),
        format!("{press:?}"),
        format!("{:?}", hover_event(130, HoverLeave)),
        format!("{key:?}"),
        format!("{:?}", motion(1, 4, 1024.0)),
    ];
    assert_eq!(
        log, expected,
        "coalesced hover+scroll burst must land on exact final state while preserving Press barrier"
    );
}
