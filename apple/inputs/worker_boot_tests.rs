//! Deterministic unit tests for one-shot quiet-idle macOS malloc reclamation.
use super::*;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

struct Counter {
    fires: Mutex<Vec<Instant>>,
    cv: Condvar,
}

impl Counter {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            fires: Mutex::new(Vec::new()),
            cv: Condvar::new(),
        })
    }

    fn wait_for(&self, expected: usize, timeout: Duration) -> Vec<Instant> {
        let mut guard = self.fires.lock().unwrap();
        let deadline = Instant::now() + timeout;
        while guard.len() < expected {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (g, res) = self.cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
            if res.timed_out() {
                break;
            }
        }
        guard.clone()
    }
}

#[test]
fn quiet_idle_relief_debounces_burst_fires_once_stays_dormant_and_rearms() {
    let counter = Counter::new();
    let hook = Arc::clone(&counter);
    let delay = Duration::from_millis(80);
    let relief = IdleRelief::with_hook(delay, move || {
        let mut fires = hook.fires.lock().unwrap();
        fires.push(Instant::now());
        hook.cv.notify_all();
    });

    // Repeated arm/postpone calls during a burst postpone firing until quiet idle.
    relief.arm();
    let mut last_activity = Instant::now();
    for step in 0..4 {
        std::thread::sleep(Duration::from_millis(25));
        last_activity = Instant::now();
        if step % 2 == 0 {
            relief.arm();
        } else {
            relief.postpone();
        }
        assert!(
            counter.fires.lock().unwrap().is_empty(),
            "relief fired mid-burst at step {step}"
        );
    }

    let first = counter.wait_for(1, Duration::from_secs(2));
    assert_eq!(first.len(), 1, "expected exactly one fire after quiet idle");
    assert!(
        first[0].saturating_duration_since(last_activity) >= Duration::from_millis(65),
        "relief fired before the quiet window elapsed"
    );

    // Dormant state must never re-fire while idle, and postpone must not re-arm it.
    relief.postpone();
    let still_idle = counter.wait_for(2, Duration::from_millis(220));
    assert_eq!(
        still_idle.len(),
        1,
        "dormant idle relief re-fired without new activity"
    );

    // Subsequent burst activity re-arms for one fresh quiet-idle fire.
    let rearm_at = Instant::now();
    relief.arm();
    let second = counter.wait_for(2, Duration::from_secs(2));
    assert_eq!(second.len(), 2, "relief did not re-arm after second burst");
    assert!(
        second[1].saturating_duration_since(rearm_at) >= Duration::from_millis(65),
        "re-armed relief fired before quiet window"
    );

    let after_second = counter.wait_for(3, Duration::from_millis(220));
    assert_eq!(
        after_second.len(),
        2,
        "re-armed relief failed to return to dormant state"
    );
}

#[test]
fn dropping_armed_idle_relief_cancels_pending_fire() {
    let counter = Counter::new();
    let hook = Arc::clone(&counter);
    let relief = IdleRelief::with_hook(Duration::from_millis(50), move || {
        let mut fires = hook.fires.lock().unwrap();
        fires.push(Instant::now());
        hook.cv.notify_all();
    });
    relief.arm();
    drop(relief);

    let fires = counter.wait_for(1, Duration::from_millis(180));
    assert!(fires.is_empty(), "dropped IdleRelief must not fire");
}

#[test]
fn real_malloc_zone_pressure_relief_runs_cleanly_on_macos() {
    let mut blocks: Vec<Vec<u8>> = (0..64).map(|i| vec![i as u8; 128 * 1024]).collect();
    std::hint::black_box(&blocks);
    blocks.clear();
    drop(blocks);
    release_malloc_pages();
}
