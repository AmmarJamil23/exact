//! Dual Apple clocks for `exact-game-mount` (LLP 1187.000 A12).
//!
//! - `HostTime`: monotonic uptime nanoseconds on `CACurrentMediaTime`'s clock
//!   (matches `UITouch.timestamp`, `CAMetalDisplayLinkUpdate.targetTimestamp`,
//!   and `MTLDrawable.presentedTime`).
//! - `WallTime`: launch Unix epoch nanoseconds plus elapsed continuous monotonic
//!   time (`CLOCK_MONOTONIC_RAW` / `mach_continuous_time`), which counts sleep
//!   and never jumps backward on NTP or manual clock edits.

use exact_game_host::{HostTime, WallTime};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(target_vendor = "apple")]
const CLOCK_MONOTONIC_RAW: i32 = 4;

#[cfg(target_vendor = "apple")]
#[allow(unsafe_code)]
fn continuous_ns() -> u64 {
    extern "C" {
        fn clock_gettime_nsec_np(clock_id: i32) -> u64;
    }
    // SAFETY: `clock_gettime_nsec_np` is a pure Darwin libc read of the kernel clock.
    unsafe { clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) }
}

/// Session-owned dual clock state (zero process-global mutable state, P12).
#[derive(Clone, Copy, Debug)]
pub struct AppleClocks {
    pub(super) launch_wall_ns: u64,
    #[cfg(target_vendor = "apple")]
    launch_continuous_ns: u64,
    #[cfg(not(target_vendor = "apple"))]
    launch_instant: std::time::Instant,
}

impl Default for AppleClocks {
    fn default() -> Self {
        Self::new()
    }
}

impl AppleClocks {
    pub fn new() -> Self {
        let launch_wall_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_nanos()).ok())
            .unwrap_or(0);
        Self {
            launch_wall_ns,
            #[cfg(target_vendor = "apple")]
            launch_continuous_ns: continuous_ns(),
            #[cfg(not(target_vendor = "apple"))]
            launch_instant: std::time::Instant::now(),
        }
    }

    /// Monotonic host time in nanoseconds on the display/input clock.
    pub fn monotonic(&self) -> HostTime {
        #[cfg(target_vendor = "apple")]
        {
            HostTime(exact_gpu_metal::MetalDevice::host_time_ns())
        }
        #[cfg(not(target_vendor = "apple"))]
        {
            HostTime(u64::try_from(self.launch_instant.elapsed().as_nanos()).unwrap_or(u64::MAX))
        }
    }

    /// Continuous wall time in Unix nanoseconds (advances across device sleep).
    pub fn wall(&self) -> WallTime {
        #[cfg(target_vendor = "apple")]
        let elapsed = continuous_ns().saturating_sub(self.launch_continuous_ns);
        #[cfg(not(target_vendor = "apple"))]
        let elapsed = u64::try_from(self.launch_instant.elapsed().as_nanos()).unwrap_or(u64::MAX);
        WallTime(self.launch_wall_ns.saturating_add(elapsed))
    }

    /// Converts a UIKit/QuartzCore event timestamp in seconds into `HostTime`.
    /// Non-positive or non-finite timestamps fall back to [`Self::monotonic`].
    pub fn event_time(&self, timestamp_s: f64) -> HostTime {
        if timestamp_s.is_finite() && timestamp_s > 0.0 {
            if let Ok(dur) = Duration::try_from_secs_f64(timestamp_s) {
                if let Ok(ns) = u64::try_from(dur.as_nanos()) {
                    return HostTime(ns);
                }
            }
        }
        self.monotonic()
    }
}

#[test]
fn a_world_resumes_at_mount_before_lifecycle_events_can_queue() {
    use crate::{AppleWindow, Sides, WorldSession};
    let (tx, rx) = std::sync::mpsc::channel();
    let session = WorldSession::start_rendered(
        "world",
        AppleWindow::Headless,
        crate::view_facts([64, 64], 1.0),
        Sides::new(std::sync::Arc::new(|| {})),
        None,
        move |_, _, at| {
            tx.send(at).unwrap();
            Err(exact_game_host::Refusal("stop at mount".into()))
        },
    )
    .unwrap();
    assert_eq!(rx.recv().unwrap().0, session.clocks.launch_wall_ns);
}
