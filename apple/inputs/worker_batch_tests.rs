//! Integration tests for `WorkerSession` batched HTTP delivery and hover+scroll coalescing.
use super::*;

#[test]
fn worker_session_batches_25_http_deliveries_preserving_errors_kept_and_followups() {
    let mut src = String::from(
        "type Card = { title: string, score: number }\n\
         type Follow = { tag: string }\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "source card{i}() -> Card:\n  url \"https://api.example/card/{i}\"\n"
        ));
    }
    src.push_str(
        "source followCard(name: string) -> Follow:\n  url \"https://api.example/follow/{name}\"\n\
         component App:\n",
    );
    for i in 0..25 {
        let keep = if i == 0 { " keep" } else { "" };
        src.push_str(&format!(
            "  resource c{i} = card{i}() as shape Card else empty(){keep}\n"
        ));
    }
    src.push_str(
        "  resource follow = followCard(c3.title) when c3.score > 0 as shape Follow else empty()\n  view:\n    column:\n      text `follow:${follow.tag}`\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "      text (failed(c{i}) ? `err:{i}` : `${{c{i}.title}}:${{c{i}.score}}`)\n"
        ));
    }
    let plan = contract::compile(&src).unwrap().encode();

    struct PollState {
        started: Vec<*mut c_void>,
    }
    extern "C" fn on_start(ctx: *mut c_void, req: *mut c_void) {
        unsafe { (*ctx.cast::<PollState>()).started.push(req) };
    }
    extern "C" fn on_abort(_: *mut c_void, _: u64) {}

    unsafe {
        let session = grid_worker(&plan, 210, 16.0);
        let wake = attach_wake(session);
        let _rev1 = wait_revision(session, &wake);

        let mut poll = PollState {
            started: Vec::new(),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while poll.started.len() < 25 && Instant::now() < deadline {
            exact_worker_carrier_poll(session, ptr::from_mut(&mut poll).cast(), on_start, on_abort);
            if poll.started.len() < 25 {
                std::thread::yield_now();
            }
        }
        assert_eq!(poll.started.len(), 25, "expected 25 initial HTTP requests");

        // Hold worker inside a no-op resize wake so all 25 deliveries enqueue together.
        let ws = &mut *session.cast::<WorkerSession>();
        ws.worker.as_ref().unwrap().turns(0).unwrap();
        let hold = wake.count.lock().unwrap();
        ws.worker
            .as_ref()
            .unwrap()
            .resize(Viewport {
                width: 400.0,
                height: 700.0,
                font: 16.0,
            })
            .unwrap();
        let resized = ws.take_waiting_ms(5000).expect("resize");
        assert!(exact_worker_acknowledge(session, &receipt(&resized)));

        for (i, req) in poll.started.drain(..).enumerate() {
            let reply = if i == 12 {
                crate::transport::exact_carrier_failure(c"network-down".as_ptr(), 0)
            } else {
                let r = crate::transport::exact_carrier_response(200);
                let body = format!(r#"{{"title":"Card{i}","score":{}}}"#, i + 1);
                crate::transport::exact_carrier_body(r, body.as_ptr(), body.len());
                r
            };
            let mut v_len = 0;
            let v_ptr = exact_worker_carrier_deliver(session, req, reply, &mut v_len);
            let verdict = std::str::from_utf8(slice::from_raw_parts(v_ptr, v_len)).unwrap();
            assert_eq!(verdict, "Accepted");
            exact_worker_carrier_release(req);
        }
        drop(hold);

        let rev2 = wait_revision(session, &wake);
        let texts = revision_texts(&rev2);
        assert!(texts.iter().any(|t| t == "Card0:1"), "card 0 must render");
        assert!(
            texts.iter().any(|t| t == "err:12"),
            "error reply #12 must render"
        );
        assert!(
            texts.iter().any(|t| t == "Card24:25"),
            "card 24 must render"
        );

        let mut kept_len = 0;
        let kept_ptr = exact_worker_carrier_take_kept(session, &mut kept_len);
        assert!(
            !kept_ptr.is_null() && kept_len > 0,
            "kept bytes must be published once"
        );
        crate::transport::exact_carrier_free_bytes(kept_ptr.cast_mut(), kept_len);

        // Follow-up request triggered by card 3 must be emitted.
        let deadline = Instant::now() + Duration::from_secs(5);
        while poll.started.is_empty() && Instant::now() < deadline {
            exact_worker_carrier_poll(session, ptr::from_mut(&mut poll).cast(), on_start, on_abort);
            if poll.started.is_empty() {
                std::thread::yield_now();
            }
        }
        assert_eq!(
            poll.started.len(),
            1,
            "follow-up request must not be dropped"
        );
        let follow_req = poll.started.pop().unwrap();
        let mut url_len = 0;
        let url_ptr = exact_worker_carrier_url(follow_req, &mut url_len);
        let url = std::str::from_utf8(slice::from_raw_parts(url_ptr, url_len)).unwrap();
        assert!(
            url.ends_with("/follow/Card3"),
            "unexpected follow-up url: {url}"
        );
        exact_worker_carrier_release(follow_req);

        assert!(take_worker_error(session).is_empty());
        exact_worker_free(session);
    }
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn worker_session_60_event_hover_scroll_burst_zero_queue_full_and_exact_final_state() {
    let mut src = String::from(
        "component App:\n  state hovered = -1\n  state offset = 0\n  state clicks = 0\n  action onHover(idx: number, entered: bool):\n    if entered:\n      hovered = idx\n    elif hovered == idx:\n      hovered = -1\n  action onScroll(x: number, y: number, e: ScrollEvent):\n    offset = y\n  action onClick:\n    clicks = clicks + 1\n  view:\n    column width=\"100%\":\n      text `state:${hovered}:${offset}:${clicks}`\n      button \"Tap\" press=onClick\n      scroll width=\"100%\" height=120 scroll=onScroll:\n        column width=\"100%\":\n",
    );
    for i in 0..32 {
        src.push_str(&format!(
            "          box height=30 flex-shrink=0 hover=onHover({i}):\n            text `Row {i}`\n"
        ));
    }
    let plan = contract::compile(&src).unwrap().encode();
    let viewport = Viewport {
        width: 400.0,
        height: 400.0,
        font: 16.0,
    };
    let mut worker = WorkerSession::start(
        move |_| {
            let mut engine = core_engine(
                &plan,
                211,
                Box::new(PlatformMeasure(measure_fixed)),
                viewport,
            )?;
            engine.install_hover_receiver();
            Ok(engine)
        },
        true,
        400.0,
    );
    let raw = ptr::from_mut(&mut worker).cast::<c_void>();
    unsafe {
        let wake = attach_wake(raw);
        let rev1 = wait_revision(raw, &wake);
        let id_ptr = exact_worker_shown_identity(raw);
        assert!(!id_ptr.is_null());

        let scroll_node = rev1
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
            .expect("scroll node");
        let button_node = rev1
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .expect("button node");
        let hover_nodes: Vec<_> = rev1
            .nodes
            .iter()
            .filter(|n| n.flags & exact_scene::flag::NATIVEHOVER != 0)
            .copied()
            .collect();
        assert_eq!(hover_nodes.len(), 32, "expected 32 hoverable rows");

        let ws = &mut *raw.cast::<WorkerSession>();
        ws.worker.as_ref().unwrap().turns(0).unwrap();

        // Hold the worker inside a resize wake so all 90+ hover/scroll events hit the queue while busy.
        let hold = wake.count.lock().unwrap();
        ws.worker
            .as_ref()
            .unwrap()
            .resize(Viewport {
                width: 410.0,
                height: 400.0,
                font: 16.0,
            })
            .unwrap();
        let resized = ws.take_waiting_ms(5000).expect("resize");
        let h = resized.header;
        assert!(exact_worker_acknowledge(raw, &receipt(&resized)));

        let scroll_target = Target::new(h.revision, scroll_node.node, scroll_node.generation);
        let mut queued = false;
        // Fire 90 interleaved hover+scroll events across 30 rows (exceeding WORKER_QUEUE_CAPACITY=64).
        for step in 0..30usize {
            let prev = hover_nodes[step];
            let next = hover_nodes[step + 1];
            let prev_t = Target::new(h.revision, prev.node, prev.generation);
            let next_t = Target::new(h.revision, next.node, next.generation);
            assert!(
                exact_worker_native(raw, &prev_t, id_ptr, 8, 0, ptr::null(), 0, &mut queued),
                "HoverLeave step {step} must never hit QueueFull"
            );
            assert!(
                exact_worker_native(raw, &next_t, id_ptr, 7, 0, ptr::null(), 0, &mut queued),
                "HoverEnter step {step} must never hit QueueFull"
            );
            assert!(
                exact_worker_scrolled(
                    raw,
                    h.session,
                    h.generation,
                    &scroll_target,
                    f64::from(((step + 1) * 20) as u32),
                    840.0,
                    false,
                ),
                "Scroll step {step} must never hit QueueFull"
            );
        }
        // Post a press after the burst to verify pending_shown alignment stayed exact.
        let btn_t = Target::new(h.revision, button_node.node, button_node.generation);
        assert!(exact_worker_press(raw, &btn_t, id_ptr, &mut queued));
        assert!(queued);

        drop(hold);
        let ws = &mut *raw.cast::<WorkerSession>();
        ws.worker.as_ref().unwrap().turns(0).unwrap();
        let mut final_rev = ws.drain_mailbox();
        if final_rev.is_none() {
            final_rev = Some(*wait_revision(raw, &wake));
        }
        let rev = final_rev.expect("settled burst revision");
        let texts = revision_texts(&rev);
        assert!(
            texts.iter().any(|t| t == "state:30:600:1"),
            "expected final hover=30, scroll=600, clicks=1; got {:?}",
            &texts[..texts.len().min(6)]
        );
        assert!(
            take_worker_error(raw).is_empty(),
            "burst must leave session error empty"
        );
        crate::captured::exact_shown_identity_release(id_ptr);
    }
}

#[test]
#[ignore = "release AB/BA WorkerSession 25-reply keep burst benchmark"]
fn bench_worker_session_25_keep_burst() {
    let mut src = String::from(
        "type Row = { id: string, title: string, preview: string, badge: string }\n\
         type Section = { title: string, count: number, rows: Row[] }\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "source sec{i}() -> Section:\n  url \"https://api.example/sections/{i}\"\n"
        ));
    }
    src.push_str("component App:\n");
    for i in 0..25 {
        src.push_str(&format!(
            "  resource s{i} = sec{i}() as shape Section else empty() keep\n"
        ));
    }
    src.push_str(
        "  view:\n    scroll width=\"100%\" height=800:\n      column padding=16 gap=12 width=\"100%\":\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "        column padding=10 gap=6 width=\"100%\":\n\
             \x20         text s{i}.title\n\
             \x20         for item in s{i}.rows key=item.id:\n\
             \x20           text item.title\n"
        ));
    }
    let plan = contract::compile(&src).unwrap().encode();
    let payloads: Vec<Vec<u8>> = (0..25)
        .map(|i| {
            let mut rows = String::from("[");
            for r in 0..12 {
                if r > 0 {
                    rows.push(',');
                }
                rows.push_str(&format!(
                    r#"{{"id":"s{i}-r{r}","title":"Section {i} Item {r}","preview":"Workspace preview text for item {r} in section {i}.","badge":"active"}}"#
                ));
            }
            rows.push(']');
            format!(r#"{{"title":"Section {i} Overview","count":12,"rows":{rows}}}"#).into_bytes()
        })
        .collect();

    struct PollState {
        started: Vec<*mut c_void>,
    }
    extern "C" fn on_start(ctx: *mut c_void, req: *mut c_void) {
        unsafe { (*ctx.cast::<PollState>()).started.push(req) };
    }
    extern "C" fn on_abort(_: *mut c_void, _: u64) {}

    let run_once = || -> (f64, u64) {
        unsafe {
            let session = grid_worker(&plan, 220, 15.0);
            let wake = attach_wake(session);
            let init = wait_revision(session, &wake);
            let start_rev = init.header.revision;

            let mut poll = PollState {
                started: Vec::new(),
            };
            let deadline = Instant::now() + Duration::from_secs(5);
            while poll.started.len() < 25 && Instant::now() < deadline {
                exact_worker_carrier_poll(
                    session,
                    ptr::from_mut(&mut poll).cast(),
                    on_start,
                    on_abort,
                );
                if poll.started.len() < 25 {
                    std::thread::yield_now();
                }
            }
            assert_eq!(poll.started.len(), 25);

            let ws = &mut *session.cast::<WorkerSession>();
            ws.worker.as_ref().unwrap().turns(0).unwrap();

            // Hold wake lock during a resize so all 25 HTTP deliveries enqueue together.
            let hold = wake.count.lock().unwrap();
            ws.worker
                .as_ref()
                .unwrap()
                .resize(Viewport {
                    width: 1200.0,
                    height: 800.0,
                    font: 15.0,
                })
                .unwrap();
            let resized = ws.take_waiting_ms(5000).expect("resize");
            let base_rev = resized.header.revision;
            assert!(exact_worker_acknowledge(session, &receipt(&resized)));

            let start = Instant::now();
            for (i, req) in poll.started.drain(..).enumerate() {
                let r = crate::transport::exact_carrier_response(200);
                let body = &payloads[i];
                crate::transport::exact_carrier_body(r, body.as_ptr(), body.len());
                let mut v_len = 0;
                let v_ptr = exact_worker_carrier_deliver(session, req, r, &mut v_len);
                let verdict = std::str::from_utf8(slice::from_raw_parts(v_ptr, v_len)).unwrap();
                assert_eq!(verdict, "Accepted");
                exact_worker_carrier_release(req);
            }
            drop(hold);

            let mut final_rev = base_rev;
            loop {
                let rev = wait_revision(session, &wake);
                final_rev = rev.header.revision;
                let texts = revision_texts(&rev);
                if texts.iter().any(|t| t == "Section 24 Overview") {
                    assert!(texts.iter().any(|t| t == "Section 0 Overview"));
                    break;
                }
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let _ = start_rev;
            exact_worker_free(session);
            (ms, final_rev - base_rev)
        }
    };

    let _ = run_once();
    let trials = 9;
    let mut times = Vec::with_capacity(trials);
    let mut projs = Vec::with_capacity(trials);
    for _ in 0..trials {
        let (ms, p) = run_once();
        times.push(ms);
        projs.push(p);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    projs.sort();
    let mid = trials / 2;
    println!(
        "SESSION_BENCH median_ms={:.3} min_ms={:.3} max_ms={:.3} projections={}",
        times[mid],
        times[0],
        times[trials - 1],
        projs[mid]
    );
}
