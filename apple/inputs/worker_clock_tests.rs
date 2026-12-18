use super::*;

static WORKER_CLOCK_BITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
unsafe extern "C" fn test_worker_uptime() -> f64 {
    f64::from_bits(WORKER_CLOCK_BITS.load(Ordering::SeqCst))
}
unsafe extern "C" fn test_fixed_uptime() -> f64 {
    250_000_000.0
}
unsafe extern "C" fn test_nan_uptime() -> f64 {
    f64::NAN
}
unsafe extern "C" fn test_inf_uptime() -> f64 {
    f64::INFINITY
}

struct WorkerGuard(*mut c_void);
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        unsafe { exact_worker_free(self.0) };
    }
}

unsafe fn take_worker_error(session: *mut c_void) -> String {
    let mut len = 0usize;
    let ptr = exact_worker_error(session, &mut len);
    if len == 0 {
        return String::new();
    }
    std::str::from_utf8(slice::from_raw_parts(ptr, len))
        .unwrap()
        .to_owned()
}

#[test]
fn shared_clock_anchors_unsampled_and_sampled_states_and_refuses_non_finite() {
    let uptime = 250_000_000.0_f64;
    let mut unsampled = SharedClock::new();
    assert_eq!(unsampled.last_ms, 0.0);
    assert!(unsampled.set_host(test_nan_uptime).is_err());
    assert!(unsampled.host_origin.is_none() && unsampled.now_fn.is_none());
    assert!(unsampled.set_host(test_fixed_uptime).is_ok());
    assert!(unsampled.host_origin.is_some());
    let engine_ms = unsampled.to_engine_ms(uptime);
    let upper = unsampled.boot.elapsed().as_secs_f64() * 1000.0 + 5.0;
    assert!(engine_ms >= 0.0 && engine_ms <= upper);
    let saved_origin = unsampled.host_origin;
    assert!(unsampled.set_host(test_inf_uptime).is_err());
    assert_eq!(unsampled.host_origin, saved_origin);
    assert!(unsampled.now_fn.is_some());

    let mut sampled = SharedClock::new();
    sampled.last_ms = 5_000.0;
    assert!(sampled.set_host(test_fixed_uptime).is_ok());
    assert!(sampled.to_engine_ms(uptime) >= 5_000.0);
}

#[test]
fn worker_deferred_open_reports_clock_refusals_and_anchors_frame_wakes() {
    let source = concat!(
        "type Time = { epochAtZero: number, utcOffset: number }\n",
        "component App\n",
        "  state ticks = 0\n",
        "  state wall = 0\n",
        "  resource time = exactTime() as shape Time\n",
        "  action onTick\n",
        "    ticks = ticks + 1\n",
        "    wall = time.epochAtZero + performanceNow()\n",
        "  task tick mount\n",
        "    every(frame, onTick)\n",
        "  view\n",
        "    text `${ticks}:${floor(wall)}`\n",
    );
    let plan = contract::compile(source).unwrap().encode();
    let uptime = 250_000_000.0_f64;
    WORKER_CLOCK_BITS.store(uptime.to_bits(), Ordering::SeqCst);
    unsafe {
        let raw = exact_worker_create_inputs(
            plan.as_ptr(),
            plan.len(),
            1,
            390.0,
            700.0,
            17.0,
            Some(measure_fixed),
            ptr::dangling_mut(),
        );
        assert!(!raw.is_null());
        let session = WorkerGuard(raw);
        let wake = attach_wake(session.0);

        assert!(!exact_worker_live_clock(session.0, test_nan_uptime));
        let err = take_worker_error(session.0);
        assert!(err.contains("non-finite") && err.contains("finite monotonic milliseconds"));
        assert!(take_worker_error(session.0).is_empty());
        assert!(exact_worker_live_clock(session.0, test_worker_uptime));
        assert!(!exact_worker_live_clock(session.0, test_inf_uptime));
        assert!(take_worker_error(session.0).contains("non-finite"));

        assert!(exact_worker_open(session.0, b"/".as_ptr(), 1));
        let rev1 = wait_revision(session.0, &wake);
        let mut snap = exact_scene::Snapshot::default();
        snap.apply(&rev1).unwrap();
        let (mut when, mut leeway, mut arm_ptr) = (0.0_f64, 0.0_f64, ptr::null_mut());
        assert!(exact_worker_deadline(
            session.0,
            uptime,
            &mut when,
            &mut leeway,
            &mut arm_ptr
        ));
        assert!(!arm_ptr.is_null());
        let arm = Box::from_raw(arm_ptr);
        assert!(
            arm.time.at_ms < 5_000.0,
            "engine deadline included uptime: {}",
            arm.time.at_ms
        );
        assert!(when >= uptime && when < uptime + 5_000.0);

        WORKER_CLOCK_BITS.store(when.to_bits(), Ordering::SeqCst);
        let mut ran = false;
        assert!(exact_worker_wake(session.0, &*arm, when, &mut ran));
        let rev2 = wait_revision(session.0, &wake);
        snap.apply(&rev2).unwrap();
        let text = snap
            .all_reading_order()
            .into_iter()
            .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
            .next()
            .expect("worker text after wake");
        assert_eq!(text.split_once(':').unwrap().0, "1");
    }
}
