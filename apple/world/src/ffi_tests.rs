use super::*;

type Facts = fn(u32, u32, f32) -> Option<([u32; 2], ViewFacts)>;

/// The layer and the world get the same pixels, each side within 1..=8,192.
fn clamps(facts_of: Facts) -> Result<(), String> {
    for (w, h, scale, want) in [
        (20_000, 20_000, 2.0, [8_192, 8_192]),
        (8_193, 10, 1.0, [8_192, 10]),
        (0, 0, 3.0, [1, 1]),
        (390, 844, f32::NAN, [390, 844]),
        (1_170, 2_532, 3.0, [1_170, 2_532]),
    ] {
        let (pixels, facts) = facts_of(w, h, scale).ok_or("refused")?;
        if pixels != want || facts.pixels() != Ok(pixels) {
            return Err(format!(
                "{w}x{h}@{scale}: layer {pixels:?}, world {facts:?}"
            ));
        }
    }
    Ok(())
}

#[test]
fn the_layer_and_the_world_get_the_same_clamped_pixels() {
    clamps(layer_facts).unwrap();
}

/// Seed: the layer given the pixels as passed, unclamped.
#[test]
fn seeded_unclamped_layer_pixels_are_refused() {
    let unclamped: Facts = |w, h, scale| Some(([w, h], crate::view_facts([w, h], scale)));
    assert!(clamps(unclamped).is_err());
}

#[test]
fn hid_usage_maps_letters_digits_arrows_and_rejects_unknown() {
    assert_eq!(hid_usage_to_w3c_code(0x04), Some("KeyA"));
    assert_eq!(hid_usage_to_w3c_code(0x08), Some("KeyE"));
    assert_eq!(hid_usage_to_w3c_code(0x1A), Some("KeyW"));
    assert_eq!(hid_usage_to_w3c_code(0x1D), Some("KeyZ"));
    assert_eq!(hid_usage_to_w3c_code(0x1E), Some("Digit1"));
    assert_eq!(hid_usage_to_w3c_code(0x27), Some("Digit0"));
    assert_eq!(hid_usage_to_w3c_code(0x28), Some("Enter"));
    assert_eq!(hid_usage_to_w3c_code(0x29), Some("Escape"));
    assert_eq!(hid_usage_to_w3c_code(0x2C), Some("Space"));
    assert_eq!(hid_usage_to_w3c_code(0x52), Some("ArrowUp"));
    assert_eq!(hid_usage_to_w3c_code(0xE1), Some("ShiftLeft"));
    assert_eq!(hid_usage_to_w3c_code(0xFFFF), None);
}

use crate::hosted::{Seed, FIXTURE};
use crate::{AppleDeviceEvent, AppleWindow, Sides};
use exact_game_host::{Made, Refusal, WallTime};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn until<T>(bound: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + bound;
    loop {
        if let Some(value) = f() {
            return Some(value);
        }
        if Instant::now() > end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A headless session of `row` with a seed, as `exact_world_mount` makes one.
fn mounted(row: &WorldRow, seed: Seed, store: Option<PathBuf>) -> *mut ExactWorldHandle {
    let mut sides = Sides::new(Arc::new(|| {}));
    sides.seed = seed;
    let facts = crate::view_facts([64, 64], 1.0);
    let session =
        WorldSession::start_row_with(row, AppleWindow::Headless, facts, sides, store).unwrap();
    Box::into_raw(Box::new(ExactWorldHandle {
        inner: HandleInner::Live {
            session,
            #[cfg(target_vendor = "apple")]
            host_layer: None,
            _wake: Arc::new(WakeCallback {
                context: 0,
                signal: None,
                release: None,
            }),
        },
    }))
}

fn record(handle: *mut ExactWorldHandle) -> Option<String> {
    let mut buf = [0u8; 256];
    let n = unsafe { exact_world_take_record(handle, buf.as_mut_ptr(), buf.len()) };
    (n > 0).then(|| String::from_utf8(buf[..n].to_vec()).unwrap())
}

/// Reclaims the handle and closes its session whole, joining its thread.
fn close_joined(handle: *mut ExactWorldHandle) -> Option<Vec<u8>> {
    match unsafe { Box::from_raw(handle) }.inner {
        HandleInner::Live { session, .. } => session.close(),
        HandleInner::Ended { .. } => None,
    }
}

/// A world posted to once is closed and joined; a second session on its
/// directory, with `seed`, answers its first record.
fn relaunched(seed: Seed) -> String {
    let dir = std::env::temp_dir().join(format!(
        "exact-world-ffi-relaunch-{seed:?}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let bound = Duration::from_secs(3);
    let first = mounted(&FIXTURE, Seed::None, Some(dir.clone()));
    until(bound, || record(first)).expect("ready");
    let text = "hi";
    assert!(unsafe { exact_world_post_message(first, text.as_ptr(), text.len()) });
    let posted = r#"{"presented":true,"taps":0,"messages":1}"#;
    until(bound, || record(first).filter(|r| r == posted)).expect("the post ran");
    assert!(close_joined(first).is_some(), "the close saved");
    let second = mounted(&FIXTURE, seed, Some(dir.clone()));
    let restored = until(bound, || record(second)).expect("the relaunch's record");
    close_joined(second);
    std::fs::remove_dir_all(&dir).unwrap();
    restored
}

#[test]
fn a_relaunch_reads_the_save_its_directory_holds() {
    assert_eq!(
        relaunched(Seed::None),
        r#"{"presented":true,"taps":0,"messages":1}"#
    );
}

#[test]
fn seeded_relaunch_that_ignores_the_save_on_disk_is_refused() {
    assert_eq!(
        relaunched(Seed::IgnoreStore),
        r#"{"presented":true,"taps":0,"messages":0}"#
    );
}

#[test]
fn failed_turn_then_suspension_keeps_the_last_save() {
    let dir = std::env::temp_dir().join(format!("exact-failed-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bound = Duration::from_secs(3);
    let handle = mounted(&FIXTURE, Seed::None, Some(dir.clone()));
    until(bound, || record(handle)).unwrap();
    let file = dir.join("world.save");
    let post = |text: &str| {
        assert!(unsafe { exact_world_post_message(handle, text.as_ptr(), text.len()) })
    };
    post("first");
    let saved = until(bound, || std::fs::read(&file).ok()).unwrap();
    std::fs::create_dir(dir.join("world.save.partial")).unwrap();
    post("next");
    post("again");
    until(bound, || {
        record(handle).filter(|r| r.contains(r#""messages":3"#))
    })
    .unwrap();
    unsafe { exact_world_set_suspended(handle, true) };
    let mut buf = [0u8; 512];
    let n = until(bound, || {
        let n = unsafe { exact_world_take_refusal(handle, buf.as_mut_ptr(), buf.len()) };
        (n > 0).then_some(n)
    })
    .unwrap();
    let failure = std::str::from_utf8(&buf[..n]).unwrap();
    assert!(failure.contains("write a save whole"), "{failure}");
    assert!(close_joined(handle).is_some());
    assert_eq!(std::fs::read(file).unwrap(), saved);
    std::fs::remove_dir_all(dir).unwrap();
}

fn refuses(
    _args: &str,
    _kept: Option<&[u8]>,
    _at: WallTime,
    _sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    Err(Refusal("refused".into()))
}

/// Answers whether a world whose constructor refused after the mount
/// returned is seen to have ended within a second, and its refusal.
fn ends_after_a_refusal(seed: Seed) -> (bool, Option<String>) {
    let row = WorldRow {
        surface: "refused",
        make: refuses,
    };
    let handle = mounted(&row, seed, None);
    let bound = Duration::from_secs(1);
    let ended = until(bound, || unsafe { exact_world_ended(handle) }.then_some(())).is_some();
    let mut buf = [0u8; 64];
    let n = unsafe { exact_world_take_refusal(handle, buf.as_mut_ptr(), buf.len()) };
    let why = (n > 0).then(|| String::from_utf8(buf[..n].to_vec()).unwrap());
    unsafe { exact_world_close(handle) };
    (ended, why)
}

#[test]
fn a_world_whose_constructor_refused_ends_with_the_reason() {
    assert_eq!(
        ends_after_a_refusal(Seed::None),
        (true, Some("refused".into()))
    );
}

#[test]
fn seeded_end_left_unmarked_is_refused() {
    assert_eq!(
        ends_after_a_refusal(Seed::SilentEnd),
        (false, Some("refused".into()))
    );
}

#[test]
fn set_focus_and_null_guards_succeed_without_panicking() {
    let handle = mounted(&FIXTURE, Seed::None, None);
    let bound = Duration::from_secs(3);
    until(bound, || record(handle)).expect("ready");
    unsafe {
        assert!(!exact_world_set_focus(std::ptr::null_mut(), false));
        assert!(exact_world_set_focus(handle, false));
        assert!(exact_world_set_focus(handle, true));
    }
    assert!(!unsafe { exact_world_ended(handle) });
    close_joined(handle);
}

#[cfg(all(target_vendor = "apple", exact_world_snapshot))]
#[test]
fn offscreen_snapshot_captures_bgra8_frame_and_reads_on_main() {
    let mut sides = Sides::new(Arc::new(|| {}));
    sides.seed = Seed::None;
    let facts = crate::view_facts([64, 64], 1.0);
    let session =
        WorldSession::start_row_with(&FIXTURE, AppleWindow::Standalone, facts, sides, None)
            .unwrap();
    let handle = Box::into_raw(Box::new(ExactWorldHandle {
        inner: HandleInner::Live {
            session,
            host_layer: None,
            _wake: Arc::new(WakeCallback {
                context: 0,
                signal: None,
                release: None,
            }),
        },
    }));
    let mut w = 0u32;
    let mut h = 0u32;
    let mut gen = 0u64;
    // Before frame 1 completes, take_snapshot returns 0 cleanly (non-blocking).
    assert_eq!(
        unsafe {
            exact_world_take_snapshot(handle, &mut w, &mut h, &mut gen, std::ptr::null_mut(), 0)
        },
        0
    );
    unsafe {
        exact_world_enable_snapshot(handle, true);
        exact_world_set_visible(handle, true);
    }
    let bound = Duration::from_secs(5);
    let got_gen = until(bound, || {
        let mut lw = 0u32;
        let mut lh = 0u32;
        let mut lgen = 0u64;
        unsafe {
            exact_world_take_snapshot(handle, &mut lw, &mut lh, &mut lgen, std::ptr::null_mut(), 0);
        }
        (lgen > 0 && lw == 64 && lh == 64).then_some(lgen)
    })
    .expect("offscreen Metal snapshot completed");
    assert!(got_gen >= 1);
    let mut buf = vec![0u8; 64 * 64 * 4];
    let copied = unsafe {
        exact_world_take_snapshot(
            handle,
            &mut w,
            &mut h,
            &mut gen,
            buf.as_mut_ptr(),
            buf.len(),
        )
    };
    assert_eq!(copied, 64 * 64 * 4);
    assert_eq!((w, h), (64, 64));
    assert!(unsafe { exact_world_frame_count(handle) } >= 1);
    close_joined(handle);
}
