//! An application quit ends the process when `App::exiting` returns, so `quit`
//! there is the last chance for the world to write its store.
use super::{quit, quit_channel, shared, telling, window_close, Event, Note, On, Side};
use crate::world::Summary;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

#[test]
fn only_a_mac_game_with_a_store_needs_a_quit_channel() {
    use exact_game_web_fixture::{Args, Drift, IDENTITY};

    let start = crate::Start::<Drift>::new(IDENTITY, Args::default());
    assert!(quit_channel(&start).is_none());
    assert_eq!(
        quit_channel(&start.store("saves")).is_some(),
        cfg!(target_os = "macos")
    );
}

/// A window's side and a thread that stands in for its world.
struct Run {
    side: Side<(), u8>,
    /// Lets the store's write end: true writes it, false refuses it.
    allow: Sender<bool>,
    last: Receiver<bool>,
    /// The notes the loop was sent.
    notes: Receiver<Note>,
    /// Gives the events taken before the close, and the events left.
    world: JoinHandle<(Vec<Event>, Receiver<Event>)>,
}

/// The thread takes events until a close, writes its store once allowed (a
/// slow store), and tells how it ended through `telling`, as a world's does.
fn run(writes: &Arc<AtomicUsize>) -> Run {
    let ((tx, events), (allow, store), (end, last)) = (channel(), channel(), channel());
    let (to_loop, notes) = channel();
    let tell = telling(Arc::default(), Some(end), move |note| {
        drop(to_loop.send(note))
    });
    let writes = writes.clone();
    let world = std::thread::spawn(move || {
        let before = events.iter().take_while(|e| *e != Event::Close).collect();
        let wrote = store.recv().unwrap_or(false);
        if wrote {
            writes.fetch_add(1, Ordering::SeqCst);
        }
        tell(Ok(match wrote {
            true => Note::Closed(Summary::default()),
            false => Note::Stopped("the store refused the write".into()),
        }));
        (before, events)
    });
    let side = Side::new(tx, None, shared(), ());
    Run {
        side,
        allow,
        last,
        notes,
        world,
    }
}

fn accepts_quit(quit: impl Fn(&mut Side<(), u8>, &Receiver<bool>, Duration) -> Result<(), String>) {
    let bound = Duration::from_secs(30);
    let writes = Arc::new(AtomicUsize::new(0));
    let closed = Note::Closed(Summary::default());

    // A quit after the window's close returns once the store is written. It
    // has taken the world's last note, and has sent no second close.
    let mut run = run(&writes);
    run.side.forward(Event::Key("KeyD".into(), true));
    let destroyed = window_close(&On::Destroyed, Some(&mut run.side));
    assert_eq!(destroyed, Some(false));
    run.allow.send(true).unwrap();
    assert_eq!(quit(&mut run.side, &run.last, bound), Ok(()));
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    let (before, left) = run.world.join().unwrap();
    assert_eq!(run.last.try_recv(), Err(TryRecvError::Disconnected));
    assert_eq!(run.notes.try_recv(), Ok(closed.clone()));
    assert_eq!(before, [Event::Key("KeyD".into(), true)]);
    assert_eq!(left.try_recv(), Err(TryRecvError::Empty));

    // A quit with no close before it asks for one, and the world writes only
    // after that. A refused write fails the run with nothing more to show.
    for wrote in [false, true] {
        let mut run = self::run(&writes);
        run.allow.send(wrote).unwrap();
        let ended = quit(&mut run.side, &run.last, bound);
        assert_eq!(ended, wrote.then_some(()).ok_or(String::new()));
        assert_eq!(writes.load(Ordering::SeqCst), 1 + usize::from(wrote));
        let (before, left) = run.world.join().unwrap();
        assert!(before.is_empty());
        assert_eq!(left.try_recv(), Err(TryRecvError::Empty));
    }

    // A world that does not end is not waited for past the bound.
    let mut run = self::run(&writes);
    let refusal = quit(&mut run.side, &run.last, Duration::from_millis(1)).unwrap_err();
    assert!(
        refusal.contains("did not close within 0.001 s"),
        "{refusal}"
    );
    run.allow.send(false).unwrap();
    run.world.join().unwrap();

    // A world's thread that ended without a last note is not waited for.
    let (tx, _) = channel();
    let mut side = Side::new(tx, None, shared(), ());
    let last = channel().1;
    let refusal = quit(&mut side, &last, bound).unwrap_err();
    assert!(refusal.contains("ended without a last note"), "{refusal}");
    assert_eq!(writes.load(Ordering::SeqCst), 2);
}

#[test]
fn a_quit_waits_for_the_worlds_store_and_no_longer_than_its_bound() {
    accepts_quit(quit);
}

/// The host before `quit`: the window's destruction asked the world to
/// close, and the process ended with status 0 without waiting for it.
#[test]
fn seeded_quit_that_does_not_wait_for_the_world_is_refused() {
    assert!(std::panic::catch_unwind(|| accepts_quit(|_, _, _| Ok(()))).is_err());
}

/// `App` handles the loop's exit, and its handler calls `quit`. `Both`
/// forwards it (`both_forwards_every_application_handler_method_implemented_by_app`).
#[test]
fn the_apps_exit_handler_calls_quit() {
    let app = include_str!("../window.rs")
        .split_once("ApplicationHandler<Note> for App<E, G> {")
        .expect("App ApplicationHandler impl")
        .1
        .split_once("\n}\n")
        .expect("end of App impl")
        .0;
    let exiting = app.split_once("fn exiting(").expect("App::exiting").1;
    let body = exiting.split("\n    fn ").next().unwrap();
    assert!(body.contains("quit("), "App::exiting does not call quit");
}
