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
