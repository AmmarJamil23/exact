//! Screen wake lock delivery to the shell, a window, or a headless host (LLP 1125 D11).
use super::*;

const APP: &str = r#"component App
  state on = true
  state shown = true
  action flip
    on = not on
  action hide
    shown = not shown
  view
    column
      button press=flip testId="flip" height=30
        text "Flip"
      button press=hide testId="hide" height=30
        text "Hide"
      column display=(shown ? "flex" : "none")
        text "Playing" wakelock=(on ? "screen" : "none")
"#;

fn boot() -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(APP),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn tap(p: &mut Presenter<()>, name: &str) {
    let kernel = p.host().kernel();
    let view = kernel
        .node_by_key(kernel.find_by_test_id(name)[0])
        .unwrap()
        .id;
    p.tap(view).unwrap();
    p.run_commands(|| ());
}

/// The wake lock statements the shell takes now: kind 8's word each.
fn told(p: &mut Presenter<()>) -> Vec<i32> {
    p.tell_shell();
    let words = p.take_requests().unwrap_or_default();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < words.len() {
        let n = words[at + 2] as usize;
        if words[at] == 8 {
            out.push(words[at + 3]);
        }
        at += 3 + n;
    }
    out
}

#[test]
fn a_shell_is_told_when_it_changes_and_anew_after_a_reset() {
    let mut p = boot();
    p.serve_requests();
    assert_eq!(told(&mut p), [1]);
    assert!(
        told(&mut p).is_empty(),
        "a statement is told when it changes"
    );
    tap(&mut p, "flip");
    assert_eq!(told(&mut p), [0]);
    tap(&mut p, "flip");
    assert_eq!(told(&mut p), [1]);
    tap(&mut p, "hide");
    assert_eq!(told(&mut p), [0], "a display: none ancestor releases it");
    tap(&mut p, "hide");
    assert_eq!(told(&mut p), [1]);
    p.requests_reset();
    assert_eq!(told(&mut p), [1], "a reader made again is told anew");
}

#[test]
fn a_host_with_no_shell_journals_it_once() {
    let mut p = boot();
    for _ in 0..4 {
        tap(&mut p, "flip");
    }
    let journal: Vec<&str> = p.host().runner().journal().collect();
    let said = journal
        .iter()
        .filter(|l| l.contains("wakelock: unavailable"))
        .count();
    assert_eq!(said, 1, "{journal:?}");
    p.tell_shell();
    assert_eq!(p.take_requests(), None);
}

#[test]
fn the_window_tracks_holders_without_a_draw() {
    let mut p = boot();
    let changes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = changes.clone();
    p.set_wakelock(move |held| {
        seen.borrow_mut().push(held);
        Ok(())
    });
    p.run_commands(|| ());
    p.run_commands(|| ());
    assert_eq!(*changes.borrow(), [true]);
    tap(&mut p, "hide");
    tap(&mut p, "flip");
    tap(&mut p, "flip");
    assert_eq!(*changes.borrow(), [true, false]);
    tap(&mut p, "hide");
    assert_eq!(*changes.borrow(), [true, false, true]);
    assert_eq!(unavailable(&p), 0);
}

#[test]
fn the_window_reports_a_refusal_once_and_retries_on_the_next_hold() {
    let mut p = boot();
    p.set_wakelock(|held| if held { Err("refused".into()) } else { Ok(()) });
    p.run_commands(|| ());
    p.run_commands(|| ());
    assert_eq!(unavailable(&p), 1);
    tap(&mut p, "flip");
    assert_eq!(unavailable(&p), 1);
    tap(&mut p, "flip");
    assert_eq!(unavailable(&p), 2);
}

fn unavailable(p: &Presenter<()>) -> usize {
    p.host()
        .runner()
        .journal()
        .filter(|l| l.contains("wakelock: unavailable"))
        .count()
}

/// Android's reader commits after boot (the place and time, a resize) and
/// serves its shell before its loop's first turn: nothing says the lock is
/// unavailable, and the shell is told it is on.
#[test]
fn commits_before_the_shell_is_served_say_nothing() {
    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    p.serve_requests();
    p.run_commands(|| ());
    assert_eq!(unavailable(&p), 0);
    assert_eq!(told(&mut p), [1]);
}

/// A replacement advances the epoch and tells the shell the lock is off
/// when the new plan has no holder.
#[test]
fn a_replacement_advances_the_epoch_and_releases_the_lock() {
    let mut p = boot();
    p.serve_requests();
    assert_eq!(told(&mut p), [1]);
    let epoch = p.host().kernel().epoch();
    let plan = crate::test_plan("component App\n  view\n    text \"Nothing held\"\n");
    p.reload(&plan, ()).unwrap();
    assert!(p.host().kernel().epoch() > epoch);
    assert_eq!(told(&mut p), [0]);
}
