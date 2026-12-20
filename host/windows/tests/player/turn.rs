#[path = "../../src/audio.rs"]
mod audio;

use audio::State;
use display::{AudioEvent, AudioTrack};

#[test]
fn seeded_transport_only_publishes_the_latest_active_load() {
    assert!(<super::Playlist as exact_windows::Sources>::SYSTEM_PLAYBACK);
    assert!(!<() as exact_windows::Sources>::SYSTEM_PLAYBACK);
    let mut status = audio::Status::default();
    assert!(!status.publish(None));
    assert!(status.publish(Some(false)));
    assert!(!status.publish(Some(true)));
    assert_eq!(status.take(), Some(Some(true)));
    assert_eq!(status.take(), None);
    assert!(!status.publish(Some(true)));
    assert!(status.publish(Some(false)));
    assert_eq!(status.take(), Some(Some(false)));
    assert!(status.publish(None));
    assert_eq!(status.take(), Some(None));
    assert!(!status.publish(None));
}

#[cfg(windows)]
#[test]
fn seeded_panel_only_accepts_absolute_play_and_pause() {
    use windows::Media::SystemMediaTransportControlsButton as Button;
    assert_eq!(audio::button(Button::Play), Some("MediaPlay"));
    assert_eq!(audio::button(Button::Pause), Some("MediaPause"));
    for b in [Button::Next, Button::Previous, Button::Stop, Button::Rewind] {
        assert_eq!(audio::button(b), None);
    }
}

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
    assert!(state.update(Some(&pause)));
    assert_eq!(state.session(false), None);
    assert!(state.update(Some(&first)));
    assert_eq!(state.session(true), Some(false));
    let old = state.load;
    let pixel = || display::Picture {
        width: 1,
        height: 1,
        pixels: vec![0xffffffff],
    };
    assert!(!state.frame(old, pixel()));
    state.video = true;
    state.minimized = true;
    assert!(!state.frame(old, pixel()));
    state.minimized = false;
    assert!(state.frame(old, pixel()));
    assert!(!state.wants_frame(old));
    assert!(state.take_frame("b").is_none());
    assert!(state.take_frame("a").is_some());
    assert!(state.frame(old, pixel()));
    assert!(!state.update(Some(&first)));
    assert!(state.update(Some(&pause)));
    assert_eq!(state.load, old);
    state.update(Some(&other));
    let queued = AudioTrack {
        paused: true,
        ..other.clone()
    };
    state.update(Some(&queued));
    // Pause can reach the worker before it opens the next decoder.
    assert_eq!(state.session(false), Some(true));
    state.update(Some(&first));
    assert!(!state.complete(old, AudioEvent::Ended));
    assert!(!state.frame(old, pixel()));
    assert!(state.take_frame("a").is_none());
    let new = state.load;
    assert!(state.complete(new, AudioEvent::Error));
    assert!(!state.frame(new, pixel()));
    assert!(!state.complete(new, AudioEvent::Ended));
    assert!(matches!(state.event.take(), Some(AudioEvent::Error)));
    state.update(Some(&pause));
    assert_eq!(state.session(false), None);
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
