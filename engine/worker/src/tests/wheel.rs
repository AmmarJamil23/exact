use super::*;

fn wheel(target: Target, run: u64, value: &str) -> Event {
    native(target, NativeEvent::Wheel, run, value)
}

#[test]
fn wheel_burst_sums_every_delta_and_keeps_the_last_accepted_arrival() {
    check_burst("0,5,changed,1");
    check_burst("1,5,none,0");
}

fn check_burst(fields: &str) {
    let times = (1..=256).map(f64::from).chain([f64::NAN]);
    let (worker, release, log) = held_clock_worker(2, times);
    let tick = |n| {
        wheel(
            Target::new(n, 7, 1),
            0,
            &format!("{n},2,-0.125,0.75,{fields}"),
        )
    };
    let (first, replaced) = worker.post_pointer_coalesced(tick(1)).unwrap();
    assert_eq!(replaced, Coalesced::Queued);
    for i in 2..=256 {
        assert_eq!(
            worker.post_pointer_coalesced(tick(i)),
            Ok((first, Coalesced::Replaced(0)))
        );
    }
    assert_eq!(
        worker.post_pointer_coalesced(tick(257)),
        Err(Verdict::AppRefused)
    );
    assert_eq!(worker.acknowledge(ack(1)), Ok(first + 1));
    release.send(()).unwrap();
    barrier(&worker);
    let total = wheel(
        Target::new(256, 7, 1),
        0,
        &format!("256.0,2.0,-32.0,192.0,{fields}"),
    );
    assert_eq!(
        log.try_iter().collect::<Vec<_>>(),
        [format!("256 {total:?}"), "ack 1".into()]
    );
}

#[test]
fn wheel_runs_stop_at_phase_target_and_input_boundaries() {
    let h = harness(64, true, Seed::None);
    let mut sequence = h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let t = Target::new(4, 7, 1);
    let tick = "1,2,-3,4,0,0,changed,0";
    let changed = wheel(t, 0, tick);
    let mut inputs = vec![];
    for phase in ["began", "ended", "cancelled", "mayBegin"] {
        let edge = wheel(t, 0, &format!("1,2,0,0,0,0,{phase},0"));
        inputs.extend([edge.clone(), edge, changed.clone()]);
    }
    for boundary in [
        wheel(Target::new(4, 7, 2), 0, tick),
        wheel(t, 1, tick),
        wheel(t, 0, "1,2,-3,4,0,0,changed,1"),
        wheel(t, 0, "1,2,-3,4,1,0,changed,0"),
        wheel(t, 0, "1,2,-3,4,0,1,changed,0"),
        wheel(t, 0, "1,2,NaN,4,0,0,changed,0"),
        native(t, NativeEvent::Key, 1, "a"),
        Event::Press { node: 7 },
    ] {
        inputs.extend([boundary, changed.clone()]);
    }
    inputs.push(wheel(Target::new(3, 7, 1), 0, tick));
    let mouse = "1,2,-3,4,1,0,none,0";
    let discrete = wheel(t, 0, mouse);
    inputs.push(discrete.clone());
    for boundary in [
        wheel(Target::new(4, 7, 2), 0, mouse),
        wheel(t, 1, mouse),
        wheel(t, 0, "1,2,-3,4,1,0,changed,0"),
        native(t, NativeEvent::Key, 1, "a"),
    ] {
        inputs.extend([boundary, discrete.clone()]);
    }
    for fields in ["0,0,none,0", "1,0,none,1"] {
        let edge = wheel(t, 0, &format!("1,2,-3,4,{fields}"));
        inputs.extend([edge.clone(), edge, discrete.clone()]);
    }
    inputs.push(wheel(Target::new(3, 7, 1), 0, mouse));
    for event in &inputs {
        sequence += 1;
        assert_eq!(
            h.worker.post_pointer_coalesced(event.clone()),
            Ok((sequence, Coalesced::Queued)),
            "{event:?}"
        );
    }
    h.release.send(()).unwrap();
    barrier(&h.worker);
    let expected = std::iter::once(Event::Back)
        .chain(inputs)
        .map(|event| format!("{event:?}"));
    assert!(h.log.try_iter().eq(expected));
}
