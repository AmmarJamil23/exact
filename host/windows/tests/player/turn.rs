#[path = "../../src/audio.rs"]
mod audio;

use audio::State;
use display::{AudioEvent, AudioTrack};

#[test]
fn seeded_same_track_replay_retires_the_first_load() {
    let mut state = State::default();
    let first = AudioTrack {
        node: 6,
        generation: 1,
        source: "a".into(),
        paused: false,
    };
    let other = AudioTrack {
        source: "b".into(),
        ..first.clone()
    };
    let pause = AudioTrack {
        paused: true,
        ..first.clone()
    };
    assert!(state.update(Some(&first)));
    let old = state.load;
    assert!(!state.update(Some(&first)));
    assert!(state.update(Some(&pause)));
    assert_eq!(state.load, old);
    state.update(Some(&other));
    state.update(Some(&first));
    assert!(!state.complete(old, AudioEvent::Ended));
    let new = state.load;
    assert!(state.complete(new, AudioEvent::Error));
    assert!(!state.complete(new, AudioEvent::Ended));
    assert!(matches!(state.event.take(), Some(AudioEvent::Error)));
    state.update(Some(&pause));
    state.update(Some(&first));
    assert!(!state.complete(new, AudioEvent::Error));
    let active = state.load;
    state.update(None);
    assert!(!state.complete(active, AudioEvent::Ended));
}

#[cfg(windows)]
#[test]
fn seeded_media_commands_ignore_device_flags_and_leave_other_commands_to_windows() {
    for (id, name) in [
        (11, "MediaTrackNext"),
        (12, "MediaTrackPrevious"),
        (14, "MediaPlayPause"),
        (46, "MediaPlay"),
        (47, "MediaPause"),
    ] {
        for device in [0, 0x1000, 0x8000] {
            assert_eq!(
                audio::media_key((((device | id) << 16) | 8) as i32 as isize),
                Some(name)
            );
        }
    }
    for id in [1, 10, 13, 15, 45, 48] {
        assert_eq!(audio::media_key(id << 16), None);
    }
}
