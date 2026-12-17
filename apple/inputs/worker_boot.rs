use std::{ffi::c_void, ptr};

// Ask Darwin to return free boot pages on a background queue. The callback
// owns no session data and may outlive the worker.
pub(super) fn release_boot_pages() {
    extern "C" fn relieve(_: *mut c_void) {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
        }
        // SAFETY: null selects all zones and zero requests maximal relief.
        unsafe { malloc_zone_pressure_relief(ptr::null_mut(), 0) };
    }
    extern "C" {
        fn dispatch_get_global_queue(priority: isize, flags: usize) -> *mut c_void;
        fn dispatch_async_f(
            queue: *mut c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }
    // SAFETY: the global queue has process lifetime and the function ignores its context.
    unsafe {
        const DISPATCH_QUEUE_PRIORITY_BACKGROUND: isize = i16::MIN as isize;
        let queue = dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_BACKGROUND, 0);
        dispatch_async_f(queue, ptr::null_mut(), relieve);
    }
}
