//! One-shot, activity-debounced macOS malloc page reclamation after worker quiet idle.
use std::ffi::{c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const QUIET_IDLE_DELAY: Duration = Duration::from_millis(3_000);
const DISPATCH_TIME_NOW: u64 = 0;
const QOS_CLASS_UTILITY: isize = 0x11;
const RTLD_DEFAULT: *mut c_void = (-2isize) as *mut c_void;

extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn task_self_trap() -> u32;
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    fn dispatch_async_f(q: *mut c_void, ctx: *mut c_void, f: extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
    fn dispatch_after_f(
        when: u64,
        queue: *mut c_void,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
}

// Ask Darwin to return free boot pages on a background queue. The callback
// owns no session data and may outlive the worker.
pub(super) fn release_boot_pages() {
    extern "C" fn relieve(_: *mut c_void) {
        // SAFETY: null selects all zones and zero requests maximal relief.
        unsafe { malloc_zone_pressure_relief(ptr::null_mut(), 0) };
    }
    // SAFETY: the global background queue has process lifetime and relieve ignores its context.
    unsafe {
        let queue = dispatch_get_global_queue(i16::MIN as isize, 0);
        dispatch_async_f(queue, ptr::null_mut(), relieve);
    }
}

pub(super) fn release_malloc_pages() {
    unsafe {
        let _ = malloc_zone_pressure_relief(ptr::null_mut(), 0);
        // On macOS 26+ xzone malloc, zone pressure_relief is a fallback no-op and freed
        // Malloc Small/Large regions wait in the task's kernel deferred-reclamation ring.
        // Gate the 4-argument flush on the companion accounting trap introduced with that ABI.
        if !dlsym(
            RTLD_DEFAULT,
            b"mach_vm_reclaim_update_kernel_accounting_trap\0"
                .as_ptr()
                .cast::<c_char>(),
        )
        .is_null()
        {
            let sym = dlsym(
                RTLD_DEFAULT,
                b"mach_vm_deferred_reclamation_buffer_flush\0"
                    .as_ptr()
                    .cast::<c_char>(),
            );
            if !sym.is_null() {
                type FlushFn = unsafe extern "C" fn(u32, u32, *mut u64, *mut u64) -> i32;
                let flush: FlushFn = std::mem::transmute(sym);
                let mut reclaimed: u64 = 0;
                let mut next_deadline: u64 = 0;
                let _ = flush(
                    task_self_trap(),
                    u32::MAX,
                    &mut reclaimed,
                    &mut next_deadline,
                );
            }
        }
    }
}

struct Inner {
    deadline: Option<Instant>,
    scheduled: bool,
    stopped: bool,
}

struct State {
    armed: AtomicBool,
    delay: Duration,
    relief: Box<dyn Fn() + Send + Sync>,
    inner: Mutex<Inner>,
}

/// Session-owned, one-shot quiet-idle malloc relief timer (`P12`: zero global state).
///
/// Arming schedules at most one `dispatch_after_f` on `QOS_CLASS_UTILITY`; repeated turns
/// during a burst only advance the deadline in memory. After `QUIET_IDLE_DELAY` with no
/// worker activity, it fires once and goes dormant with zero timers or wakeups while idle.
pub(super) struct IdleRelief {
    state: Arc<State>,
}

impl IdleRelief {
    pub(super) fn new() -> Self {
        Self::with_hook(QUIET_IDLE_DELAY, release_malloc_pages)
    }

    pub(super) fn with_hook(delay: Duration, relief: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(State {
                armed: AtomicBool::new(false),
                delay,
                relief: Box::new(relief),
                inner: Mutex::new(Inner {
                    deadline: None,
                    scheduled: false,
                    stopped: false,
                }),
            }),
        }
    }

    pub(super) fn arm(&self) {
        let Ok(mut inner) = self.state.inner.lock() else {
            return;
        };
        if inner.stopped {
            return;
        }
        inner.deadline = Some(Instant::now() + self.state.delay);
        self.state.armed.store(true, Ordering::Release);
        if !inner.scheduled {
            inner.scheduled = true;
            let delay = self.state.delay;
            drop(inner);
            schedule_after(Arc::clone(&self.state), delay);
        }
    }

    pub(super) fn postpone(&self) {
        if !self.state.armed.load(Ordering::Acquire) {
            return;
        }
        let Ok(mut inner) = self.state.inner.lock() else {
            return;
        };
        if !inner.stopped && inner.deadline.is_some() {
            inner.deadline = Some(Instant::now() + self.state.delay);
        }
    }
}

impl Drop for IdleRelief {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.state.inner.lock() {
            inner.stopped = true;
            inner.deadline = None;
            self.state.armed.store(false, Ordering::Release);
        }
    }
}

fn schedule_after(state: Arc<State>, delay: Duration) {
    let delta = i64::try_from(delay.as_nanos()).unwrap_or(i64::MAX);
    let raw = Arc::into_raw(state).cast_mut().cast::<c_void>();
    unsafe {
        let queue = dispatch_get_global_queue(QOS_CLASS_UTILITY, 0);
        let when = dispatch_time(DISPATCH_TIME_NOW, delta);
        dispatch_after_f(when, queue, raw, on_timer);
    }
}

unsafe extern "C" fn on_timer(ctx: *mut c_void) {
    let state = Arc::from_raw(ctx.cast::<State>());
    let next = {
        let Ok(mut inner) = state.inner.lock() else {
            return;
        };
        if inner.stopped {
            inner.scheduled = false;
            inner.deadline = None;
            state.armed.store(false, Ordering::Release);
            return;
        }
        let Some(target) = inner.deadline else {
            inner.scheduled = false;
            state.armed.store(false, Ordering::Release);
            return;
        };
        let now = Instant::now();
        if target > now {
            Some(target.saturating_duration_since(now))
        } else {
            inner.deadline = None;
            inner.scheduled = false;
            state.armed.store(false, Ordering::Release);
            None
        }
    };
    match next {
        Some(remaining) => schedule_after(state, remaining),
        None => (state.relief)(),
    }
}

#[cfg(all(test, not(feature = "shown-archive"), not(exact_core_product)))]
#[path = "worker_boot_tests.rs"]
mod tests;
