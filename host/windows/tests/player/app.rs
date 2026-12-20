use super::*;
use exact_windows::{AudioEvent, Display, Held, Input};

#[test]
fn seeded_player_advances_and_rejects_a_late_end() {
    let root = tempfile::tempdir().unwrap();
    let paths = ["Night.wav", "海.mp3"].map(|name| root.path().join(name));
    for path in &paths {
        std::fs::write(path, [0; 8]).unwrap();
    }
    let queue = Playlist::open(&paths).unwrap();

    assert!(exact_windows::Program::admit(plan().unwrap(), "/").is_err());
    let mut app = Display::with_calls(plan().unwrap(), queue, (680, 510), 96, || {}).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Input::Expose, show).unwrap();
    let track = |app: &Display<Playlist>| {
        let tracks = &app.host.companion().audio;
        assert_eq!(tracks.len(), 1);
        tracks.values().next().unwrap().clone()
    };
    let stroke = |app: &mut Display<Playlist>, key, held| {
        app.dispatch(Input::Stroke(key, held, false), show).unwrap();
    };
    assert_eq!(app.host.text("title").as_deref(), Some("Night"));
    assert!(track(&app).paused);
    stroke(&mut app, " ", Held::default());
    let first = track(&app);
    assert!(!first.paused);
    app.host.audio_event(&first, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    let last = track(&app);
    assert_ne!(last.source, first.source);
    assert!(!last.paused);
    app.host.audio_event(&first, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(!track(&app).paused);
    assert_eq!(app.host.text("title").as_deref(), Some("海"));
    app.host.audio_event(&last, AudioEvent::Error).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(track(&app).paused);
    assert_eq!(
        app.host.text("status").as_deref(),
        Some("Cannot play this track")
    );
    stroke(&mut app, " ", Held::default());
    assert!(!track(&app).paused);
    app.host.audio_event(&last, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(track(&app).paused);
    assert_eq!(app.host.text("status").as_deref(), Some("Finished"));
    stroke(
        &mut app,
        "ArrowLeft",
        Held {
            control: true,
            ..Held::default()
        },
    );
    assert_eq!(track(&app).source, first.source);
    assert!(track(&app).paused);
    stroke(
        &mut app,
        "ArrowRight",
        Held {
            control: true,
            ..Held::default()
        },
    );
    assert_eq!(track(&app).source, last.source);
}

#[test]
fn seeded_snapshots_refuse_unbounded_or_unselected_tracks() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("test.wav");
    std::fs::write(&file, b"original").unwrap();
    let paths = std::slice::from_ref(&file);
    let queue = Playlist::open(paths).unwrap();
    std::fs::write(&file, b"changed").unwrap();
    assert!(queue.audio().unwrap().get("test.wav").is_none());
    assert_eq!(
        queue
            .audio()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .bytes
            .as_ref(),
        b"original"
    );
    std::fs::File::create(&file)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert!(Playlist::open(paths).is_err());
    assert!(Playlist::open(&[]).is_err());
    assert!(Playlist::open(&vec![file.clone(); MAX_TRACKS + 1]).is_err());
    assert!(Playlist::open(&[root.path().to_owned()]).is_err());
}

mod turn;
