//! Worker transport and clock C FFI entries (`LLP 1250.001`).
use super::*;

/// Shared clock state between the main thread and worker thread.
/// Keeps the worker on one monotonic epoch before and after `exact_worker_live_clock`
/// so switching to `hostNow()` never produces an epoch jump.
pub(super) struct SharedClock {
    pub(super) now_fn: Option<unsafe extern "C" fn() -> f64>,
    pub(super) boot: std::time::Instant,
    pub(super) host_origin: Option<f64>,
    pub(super) last_ms: f64,
}

impl Default for SharedClock {
    fn default() -> Self {
        Self {
            now_fn: None,
            boot: std::time::Instant::now(),
            host_origin: None,
            last_ms: 0.0,
        }
    }
}

impl SharedClock {
    pub(super) fn set_host(
        &mut self,
        now: unsafe extern "C" fn() -> f64,
    ) -> Result<(), &'static str> {
        let host_now = exact_apple_session::validate_live_clock_sample(unsafe { now() })?;
        self.now_fn = Some(now);
        // Align host uptime samples back to the worker's boot epoch so deadlines,
        // wakes, and launch wall time share one monotonic origin even before open.
        if self.host_origin.is_none() {
            let local_now = (self.boot.elapsed().as_secs_f64() * 1000.0).max(self.last_ms);
            self.host_origin = Some(host_now - local_now);
        }
        Ok(())
    }

    pub(super) fn sample(&mut self) -> f64 {
        let raw = if let Some(f) = self.now_fn {
            let host = unsafe { f() };
            match self.host_origin {
                Some(origin) => host - origin,
                None => host,
            }
        } else {
            self.boot.elapsed().as_secs_f64() * 1000.0
        };
        let value = if raw.is_finite() {
            raw.max(self.last_ms)
        } else {
            self.last_ms
        };
        self.last_ms = value;
        value
    }

    pub(super) fn project_deadline(
        &self,
        deadline: exact_engine_api::Deadline,
        host_now: f64,
    ) -> (f64, f64) {
        crate::entries::project_deadline(deadline, host_now, self.host_origin.unwrap_or(0.0))
    }

    pub(super) fn to_engine_ms(&self, host_ms: f64) -> f64 {
        match self.host_origin {
            Some(origin) => host_ms - origin,
            None => host_ms,
        }
    }
}

pub(super) type FixturesRx = Arc<(AtomicBool, Mutex<Option<Vec<u8>>>)>;

pub(super) fn take_faults(rx: &FixturesRx) -> Option<Faults> {
    if !rx.0.load(Ordering::Acquire) {
        return None;
    }
    let bytes = {
        let mut g = rx.1.lock().unwrap();
        rx.0.store(false, Ordering::Release);
        g.take()?
    };
    let text = core::str::from_utf8(&bytes).ok()?;
    Faults::new(exact_apple_session::parse_fixture_rows(text).ok()?).ok()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_fixtures(
    raw: *mut c_void,
    bytes: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if bytes.is_null() || len == 0 {
        return false;
    }
    let data = slice::from_raw_parts(bytes, len).to_vec();
    *s.fixtures_rx.1.lock().unwrap() = Some(data);
    s.fixtures_rx.0.store(true, Ordering::Release);
    // Queue a non-blocking open("/") so the worker applies fixtures and settles all
    // resource fetches on the worker thread, then wakes main once the populated scene lands.
    if let Some(ref worker) = s.worker {
        let _ = worker.open("/");
    }
    true
}

impl WorkerSession {
    pub(super) fn receive_requests(
        &mut self,
        work: Vec<Work<WorkerCapability>>,
        cancelled: Vec<Ticket>,
    ) {
        self.work_queue.extend(work);
        if !cancelled.is_empty() {
            // A request and its cancellation can arrive between carrier polls.
            // Only abort requests the host has actually started.
            let (mut small, mut len, mut mask) = ([0u64; 8], 0usize, 0u16);
            let mut big = std::collections::BTreeSet::new();
            if cancelled.len() <= small.len() {
                for &t in &cancelled {
                    if !small[..len].contains(&t) {
                        small[len] = t;
                        len += 1;
                    }
                }
                mask = (1u16 << len) - 1;
            } else {
                big.extend(cancelled.iter().copied());
            }
            let mut take = |t: Ticket| match len {
                0 => big.remove(&t),
                n => small[..n].iter().position(|&x| x == t).is_some_and(|i| {
                    let bit = 1u16 << i;
                    let was = (mask & bit) != 0;
                    mask &= !bit;
                    was
                }),
            };
            self.work_queue
                .retain(|request| !take(request.capability.ticket));
            self.pending_replies.retain(|(capability, _)| {
                #[cfg(exact_mac_modules)]
                if capability.module.is_some() {
                    return true;
                }
                #[cfg(exact_mac_calls)]
                if capability.app_call.is_some() {
                    return true;
                }
                !take(capability.ticket)
            });
            self.cancelled_queue
                .extend(cancelled.into_iter().filter(|&ticket| take(ticket)));
        }
    }

    pub(super) fn retry_replies(&mut self) {
        if self.pending_replies.is_empty() {
            return;
        }
        if let Some(worker) = &self.worker {
            if let Err(error) = worker.deliver_pending(&mut self.pending_replies) {
                self.error = format!("response delivery refused: {error:?}");
            }
            trim_deque(&mut self.pending_replies);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_poll(
    raw: *mut c_void,
    context: *mut c_void,
    start: extern "C" fn(*mut c_void, *mut c_void),
    abort: extern "C" fn(*mut c_void, u64),
) {
    let s = &mut *raw.cast::<WorkerSession>();
    if let Some(ref worker) = s.worker {
        let (work, cancelled) = worker.take_requests();
        s.receive_requests(work, cancelled);
    }
    while let Some(ticket) = s.cancelled_queue.pop_front() {
        abort(context, ticket);
    }
    trim_deque(&mut s.cancelled_queue);
    while let Some(request) = s.work_queue.pop_front() {
        start(context, Box::into_raw(Box::new(request)).cast());
    }
    trim_deque(&mut s.work_queue);
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_release(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<Work<WorkerCapability>>()));
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_ticket(raw: *const c_void) -> u64 {
    (*raw.cast::<Work<WorkerCapability>>()).capability.ticket
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_url(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let v = &(*raw.cast::<Work<WorkerCapability>>()).url;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_method(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let v = &(*raw.cast::<Work<WorkerCapability>>()).method;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_request_body(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let v = &(*raw.cast::<Work<WorkerCapability>>()).body;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_count(raw: *const c_void) -> usize {
    (*raw.cast::<Work<WorkerCapability>>()).headers.len()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_name(
    raw: *const c_void,
    index: usize,
    len: *mut usize,
) -> *const u8 {
    let v = &(&(*raw.cast::<Work<WorkerCapability>>()).headers)[index].0;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_value(
    raw: *const c_void,
    index: usize,
    len: *mut usize,
) -> *const u8 {
    let v = &(&(*raw.cast::<Work<WorkerCapability>>()).headers)[index].1;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_request_debug(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let w = &*raw.cast::<Work<WorkerCapability>>();
    let value = serde_json::json!({
        "capability": w.capability.info,
        "target": w.target,
        "method": w.method,
        "url": w.url,
        "headers": w.headers,
        "body": w.body,
        "forced": w.forced
    })
    .to_string();
    let bytes = value.into_bytes().into_boxed_slice();
    *len = bytes.len();
    Box::into_raw(bytes).cast()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_deliver(
    raw: *mut c_void,
    request: *const c_void,
    reply: *mut c_void,
    len: *mut usize,
) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    let reply = *Box::from_raw(reply.cast::<Reply>());
    let req = &*request.cast::<Work<WorkerCapability>>();
    let bytes: &[u8] = match &s.worker {
        Some(w) => {
            let res = w.deliver_or_push(
                &mut s.pending_replies,
                Some((req.capability.clone(), reply)),
            );
            trim_deque(&mut s.pending_replies);
            match res {
                Ok(()) => b"Accepted",
                Err(Verdict::Ended) => b"Ended",
                Err(v) => {
                    s.output = format!("{v:?}");
                    s.output.as_bytes()
                }
            }
        }
        None => b"Ended",
    };
    *len = bytes.len();
    bytes.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_open_kept(
    raw: *mut c_void,
    url: *const u8,
    url_len: usize,
    kept: *const u8,
    kept_len: usize,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if !kept.is_null() && kept_len > 0 {
        let bytes = slice::from_raw_parts(kept, kept_len).to_vec();
        *s.pending_kept_seed.lock().unwrap() = Some(bytes);
    }
    exact_worker_open(raw, url, url_len)
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_take_kept(
    raw: *mut c_void,
    len: *mut usize,
) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    let Some(bytes) = s.meta.0.lock().unwrap().kept_bytes.take() else {
        *len = 0;
        return ptr::null();
    };
    let mut boxed = bytes.into_boxed_slice();
    *len = boxed.len();
    let out = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    out
}

#[cfg(not(any(exact_host_appkit, test)))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_identifiers(
    _raw: *mut c_void,
    _cursor: *mut c_void,
    _ctx: *mut c_void,
    _receive: extern "C" fn(*mut c_void, u32, u32, *const u8, usize),
) -> *mut c_void {
    ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_live_clock(
    raw: *mut c_void,
    now: unsafe extern "C" fn() -> f64,
) -> bool {
    if raw.is_null() {
        return false;
    }
    let s = &mut *raw.cast::<WorkerSession>();
    let result = s.clock.lock().unwrap().set_host(now);
    match result {
        Ok(()) => true,
        Err(message) => {
            s.error = message.into();
            false
        }
    }
}

/// # Safety
/// The caller exclusively owns this worker handle during the post.
#[cfg(exact_wall_clock)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_refresh_wall_clock(raw: *mut c_void) -> bool {
    let session = &mut *raw.cast::<WorkerSession>();
    match session.queue_signal(WorkerSignal::WallClock) {
        Ok(_) => true,
        Err(error) => {
            session.error = format!("wall clock refresh refused ({error:?})");
            false
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_deadline(
    raw: *mut c_void,
    now: f64,
    when: *mut f64,
    leeway: *mut f64,
    out_arm: *mut *mut ArmedDeadline,
) -> bool {
    let s = &*raw.cast::<WorkerSession>();
    let m = s.meta.0.lock().unwrap();
    let Some(arm) = m.armed_deadline else {
        return false;
    };
    let (host_at, tol) = s.clock.lock().unwrap().project_deadline(arm.time, now);
    if !when.is_null() {
        *when = host_at;
    }
    if !leeway.is_null() {
        *leeway = tol;
    }
    if !out_arm.is_null() {
        *out_arm = Box::into_raw(Box::new(arm));
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_wake(
    raw: *mut c_void,
    arm: *const ArmedDeadline,
    now: f64,
    ran: *mut bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if !ran.is_null() {
        *ran = false;
    }
    if arm.is_null() {
        return true;
    }
    let engine_now = s.clock.lock().unwrap().to_engine_ms(now);
    let mut m = s.meta.0.lock().unwrap();
    let queued = s
        .queue_signal(WorkerSignal::Deadline(*arm, engine_now))
        .is_ok();
    if queued {
        m.armed_deadline
            .take_if(|a| a.construction == (*arm).construction && a.owner == (*arm).owner);
    }
    if !ran.is_null() {
        *ran = queued;
    }
    queued
}

#[cfg(exact_canvas_images)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_image_sizes(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> bool {
    exact_worker_image_sizes_try(raw, records, n, arena, len) == 1
}

/// # Safety
/// The session, records and source arena must be live for this call.
/// Returns one on admission, minus one on backpressure and zero on refusal.
#[cfg(exact_canvas_images)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_image_sizes_try(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> i32 {
    if n == 0 {
        return 1;
    }
    if raw.is_null() {
        return 0;
    }
    let s = &mut *raw.cast::<WorkerSession>();
    let decoded = match exact_apple_session::decode_image_sizes(records, n, arena, len) {
        Ok(d) => d,
        Err(msg) => {
            s.error = msg.into();
            return 0;
        }
    };
    match s.queue_signal(WorkerSignal::ImageSizes(decoded)) {
        Ok(_) => 1,
        Err(Verdict::QueueFull) => -1,
        Err(error) => {
            s.error = format!("image sizes refused ({error:?})");
            0
        }
    }
}
