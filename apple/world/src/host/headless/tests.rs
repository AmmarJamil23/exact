use super::*;
use std::time::Instant;

/// The wait reads the clock the host reports: a deadline 20 ms after
/// `monotonic()` ends the wait about 20 ms later, and an update's target
/// lies between the readings around it. Answers in at most two seconds.
fn waits_on_the_host_clock(own_origin: bool) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let wake = NoticeWake::default();
    let signal = wake.clone();
    std::thread::spawn(move || {
        wake.bind();
        let mut host = HeadlessHost::new(
            AppleClocks::new(),
            Arc::new(Status::default()),
            Arc::new(|| {}),
            None,
        );
        if own_origin {
            host.pacer().own_origin = Some(Instant::now());
        }
        let deadline = host.monotonic().0 + 20_000_000;
        let started = Instant::now();
        let armed = wake.arm();
        let waited = host.executor().wait(&armed, Some(deadline), u64::MAX);
        let took = started.elapsed();
        let deadline_ok =
            matches!(waited, Ok(Wait::Deadline)) && (15..1_000).contains(&took.as_millis());
        host.executor().updates(true).unwrap();
        let before = host.monotonic().0;
        let armed = wake.arm();
        let update = host.executor().wait(&armed, None, u64::MAX);
        let after = host.monotonic().0;
        let target_ok = matches!(update, Ok(Wait::Update { target, .. })
            if target >= before && target <= after + INTERVAL_NS);
        let _ = tx.send((deadline_ok, target_ok, took));
    });
    let answer = rx.recv_timeout(Duration::from_secs(2));
    // A pacer parked on another clock is released so its thread ends.
    signal.signal();
    match answer {
        Ok((true, true, _)) => Ok(()),
        Ok((deadline, target, took)) => Err(format!(
            "deadline answered in time: {deadline} ({took:?}); target on the host clock: {target}"
        )),
        Err(_) => Err("the wait did not end within two seconds of a 20 ms deadline".into()),
    }
}

#[test]
fn the_headless_wait_reads_the_clock_the_host_reports() {
    waits_on_the_host_clock(false).unwrap();
}

/// Seed: a pacer on a clock of its own origin (the forecast clock it
/// replaced) parks far past the host's deadline, and the check refuses it.
#[cfg(target_vendor = "apple")]
#[test]
fn seeded_a_pacer_on_its_own_clock_is_refused() {
    let why = waits_on_the_host_clock(true).unwrap_err();
    assert!(
        why.contains("two seconds") || why.contains("deadline"),
        "{why}"
    );
}

#[test]
fn the_null_device_keeps_no_frame() {
    let mut d = NullDevice::new(3);
    let frame = Frame {
        commands: Vec::new(),
        bytes: vec![0; 1024],
    };
    for id in 1..=100 {
        d.submit(SubmissionId(id), &frame);
        let replies = d.poll();
        assert_eq!(replies.len(), 1);
        assert!(matches!(replies[0].body, ReplyBody::Committed));
        assert_eq!(replies[0].generation, 3);
    }
    assert!(d.replies.is_empty() && d.replies.capacity() <= 4);
}
