#[test]
fn a_background_window_loses_focus_before_the_first_pad_sample() {
    use super::{mpsc, Arc, Event};
    use exact_game_session::{GamepadButton, Pad};
    let press = Pad::Button(GamepadButton::South, true);
    for background in [true, false] {
        let (tx, rx) = mpsc::channel();
        let tx = Arc::new(tx);
        let wake = super::window_wake(&tx, background);
        assert!(wake.pad(0, press));
        if background {
            assert_eq!(rx.try_recv(), Ok(Event::Focus(false)));
        }
        assert_eq!(rx.try_recv(), Ok(Event::LivePad(0, press)));
    }
}

#[test]
fn destruction_closes_the_world_and_a_late_renewal_makes_no_surface() {
    use super::{shared, window_close, Event, Note, On, Side};
    let surfaces = shared();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut side = Side::new(tx, None, surfaces.clone(), ());
    assert_eq!(window_close(&On::RedrawRequested, Some(&mut side)), None);
    assert!(side.surface_note(Note::Renew, |_| Ok(1)).is_none());
    assert_eq!(surfaces.lock().unwrap().made.take(), Some(Ok(1)));
    assert_eq!(rx.try_recv(), Ok(Event::Redraw));

    assert_eq!(window_close(&On::Destroyed, Some(&mut side)), Some(false));
    assert_eq!(rx.try_recv(), Ok(Event::Close));
    assert!(side
        .surface_note(Note::Renew, |_| panic!("made a surface after close"))
        .is_none());
    assert!(surfaces.lock().unwrap().made.is_none());
    assert!(rx.try_recv().is_err());
}
