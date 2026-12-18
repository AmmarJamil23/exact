//! Android's batched touch: all but a batch's last point reach
//! `record_pan_sample`, which takes a point it can record without a move
//! (`canvas/input.rs`, action 5). Taken or moved, the drag ends where every
//! point as a move would leave it, at the same release velocity.
use super::stage::tests::{after, phone_source, tap};
use super::*;

const SHEET: &str = r##"routes nav
  home "/"
    info "/info"
component App
  action open(url: string)
    nav = push(nav, url)
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` testId="route-home" position="absolute" inset=0 background-color="#ffffff"
            button press=open("/info") testId="open-info" height=40
              text "About"
        if e.name == "info"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium large" testId="route-info" position="absolute" inset=0
            text "About" testId="info-body"
"##;

#[test]
fn a_sheet_lifted_where_its_last_sample_was_settles_from_the_finger() {
    let release = |batched: bool| {
        let mut p = phone_source(SHEET);
        tap(&mut p, "open-info");
        after(&mut p, 1000.0);
        let (_, rest) = p.top_sheet().unwrap();
        let (t, y) = (p.host().now(), rest.1 + 10.0);
        p.pointer_down(200., y, t).unwrap();
        // Past the slop, then a move the sheet follows.
        p.pointer_move(200., y - 12., t + 16.).unwrap();
        p.pointer_move(200., y - 22., t + 32.).unwrap();
        let before = p.top_sheet().unwrap().1 .1;
        if batched {
            assert!(p.record_pan_sample(200., y - 32., t + 48.));
        } else {
            p.pointer_move(200., y - 32., t + 48.).unwrap();
        }
        // A second sample at lift would pull the velocity below the fling threshold.
        p.pointer_up(200., y - 32., t + 80.).unwrap();
        p.run_commands(|| ());
        after(&mut p, 0.0);
        let lifted = p.top_sheet().unwrap().1 .1;
        after(&mut p, 1000.0);
        (before, lifted, p.top_sheet().unwrap().1 .1)
    };
    let (before, lifted, rest) = release(false);
    assert!(lifted < before - 9., "{lifted} {before}");
    let (_, batched_lifted, batched_rest) = release(true);
    assert_eq!((batched_lifted, batched_rest), (lifted, rest));
}

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    for _ in 0..10 {
        assert!(p.pump(0.).is_none());
        let _ = p.frame();
    }
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

/// One batch as Android delivers it: each point before the last to
/// `record_pan_sample`, a full move when it refuses one, then the last.
fn batch(p: &mut Presenter<()>, points: &[(f32, f32, f64)]) {
    let (last, before) = points.split_last().unwrap();
    for &(x, y, at) in before {
        if !p.record_pan_sample(x, y, at) {
            p.pointer_move_at(x, y, at, at).unwrap();
        }
    }
    p.pointer_move_at(last.0, last.1, last.2, last.2).unwrap();
}

const READING: &str = include_str!("../../../apple/tests/fixtures/sheet-scroll.contract");

/// A list that shares a height's drag splits each point's travel between
/// the sheet and the list from where the last point left them: down 16 at
/// the sheet's `min-height` and the list's top moves neither, and up 16
/// then grows the sheet by 16. The batch's ends alone would grow nothing.
#[test]
fn a_list_sharing_a_height_drag_takes_a_reversal_at_its_clamp_point_by_point() {
    let mut p = boot(&READING.replace("state px = 320", "state px = 160"));
    let sheet = |p: &Presenter<()>| {
        let height = p.host.kernel().node(id(p, "sheet")).unwrap().frame.height;
        (height, p.scroll_of(id(p, "port")).1)
    };
    assert_eq!(sheet(&p), (160., 0.));
    p.pointer_down(180., 420., 0.).unwrap();
    p.pointer_move(180., 430., 10.).unwrap();
    assert!(!p.record_pan_sample(180., 446., 18.));
    p.pointer_move_at(180., 446., 18., 18.).unwrap();
    assert_eq!(sheet(&p), (160., 0.), "held at its min-height");
    p.pointer_move_at(180., 430., 26., 26.).unwrap();
    assert_eq!(sheet(&p), (176., 0.));
    // The same through `batch`.
    let mut q = boot(&READING.replace("state px = 320", "state px = 160"));
    q.pointer_down(180., 420., 0.).unwrap();
    q.pointer_move(180., 430., 10.).unwrap();
    batch(&mut q, &[(180., 446., 18.), (180., 430., 26.)]);
    assert_eq!(sheet(&q), (176., 0.));
}

const HEIGHT: &str = r#"component App
  state target = 180
  action release(h: number, v: number)
    target = h
  view
    box width=400 height=500
      column id="panel" testId="panel" position="absolute" bottom=0 width=400 height=target max-height=480 box-sizing="border-box"
        box testId="handle" heightDragFor="panel" heightrelease=release height=40 touch-action="none"
          text "drag"
"#;

const SWIPE: &str = r#"component App
  state count = 0
  action reply
    count = count + 1
  view
    column width=400 height=500
      box testId="row" width=400 height=100 swipe=reply swipe-follow="right" touch-action="pan-y" transition="translate -exact-spring(300, 30, 1)"
        text "swipe me"
"#;

const TRANSFORM: &str = r#"component App
  state releases = 0
  action geometry(w: number, h: number, pw: number, ph: number)
    releases = releases
  action release(x: number, y: number, s: number, vx: number, vy: number, vs: number)
    releases = releases + 1
  view
    box width=300 height=300 overflow="hidden" box-sizing="border-box"
      box id="image" width="100%" height="100%" box-sizing="border-box" translate="0px 0px" scale=1
        box transformDragFor="image" transformgeometry=geometry transformrelease=release touch-action="none" width=300 height=300 testId="photo"
"#;

/// How a drag's batches reach the presenter.
#[derive(Clone, Copy)]
enum Sent {
    /// Every point a move, as on a reader without batches.
    Moves,
    /// Android's batches, through `batch`.
    Batched,
    /// Only each batch's last point, as when the samples between were dropped.
    Ends,
}

/// The held contact's release velocity after `batches` sent as `sent`.
fn released(
    source: &str,
    down: [(f32, f32, f64); 2],
    batches: &[&[(f32, f32, f64)]],
    sent: Sent,
) -> exact_motion::Value {
    let mut p = boot(source);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(down[0].0, down[0].1, down[0].2).unwrap();
    p.pointer_move(down[1].0, down[1].1, down[1].2).unwrap();
    assert!(p.contact.as_ref().unwrap().hold.is_some(), "recognized");
    for points in batches {
        match sent {
            Sent::Moves => {
                for &(x, y, at) in *points {
                    p.pointer_move_at(x, y, at, at).unwrap();
                }
            }
            Sent::Batched => batch(&mut p, points),
            Sent::Ends => {
                let &(x, y, at) = points.last().unwrap();
                p.pointer_move_at(x, y, at, at).unwrap();
            }
        }
    }
    let held = p.contact.as_ref().unwrap().hold.as_ref().unwrap();
    held.release_velocity()
}

/// The intermediate points must affect the velocity, and batching must preserve it.
fn same_release(source: &str, down: [(f32, f32, f64); 2], batches: &[&[(f32, f32, f64)]]) {
    let moves = released(source, down, batches, Sent::Moves);
    let batched = released(source, down, batches, Sent::Batched);
    let ends = released(source, down, batches, Sent::Ends);
    let close = |a: exact_motion::Value, b: exact_motion::Value| {
        (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
    };
    assert!(close(batched, moves), "{batched:?} vs {moves:?}");
    assert!(!close(ends, moves), "{ends:?} vs {moves:?}");
}

#[test]
fn a_held_height_flick_and_reversal_release_at_every_samples_velocity() {
    let down = [(200., 340., 0.), (200., 330., 10.)];
    // Up, faster each batch, past max-height (480 at y 30), then back down.
    same_release(
        HEIGHT,
        down,
        &[
            &[(200., 320., 18.), (200., 300., 26.), (200., 260., 34.)],
            &[(200., 190., 42.), (200., 100., 50.), (200., 10., 58.)],
            &[(200., 40., 66.), (200., 100., 74.), (200., 180., 82.)],
            &[(200., 230., 90.), (200., 250., 98.), (200., 255., 106.)],
        ],
    );
}

#[test]
fn a_swipe_flick_and_reversal_release_at_every_samples_velocity() {
    let down = [(20., 40., 0.), (30., 40., 10.)];
    same_release(
        SWIPE,
        down,
        &[
            &[(34., 40., 18.), (40., 40., 26.), (60., 40., 34.)],
            &[(100., 40., 42.), (160., 40., 50.), (240., 40., 58.)],
            &[(220., 40., 66.), (170., 40., 74.), (150., 40., 82.)],
        ],
    );
}

#[test]
fn a_transform_flick_and_reversal_release_at_every_samples_velocity() {
    let down = [(280., 280., 0.), (270., 270., 10.)];
    same_release(
        TRANSFORM,
        down,
        &[
            &[(266., 264., 18.), (258., 254., 26.), (240., 230., 34.)],
            &[(210., 190., 42.), (170., 140., 50.), (120., 80., 58.)],
            &[(140., 100., 66.), (180., 140., 74.), (200., 160., 82.)],
        ],
    );
}

#[test]
fn a_held_height_under_a_relative_max_height_takes_each_point_as_a_move() {
    let source = HEIGHT.replace("max-height=480", r#"max-height="96vh""#);
    let down = [(200., 340., 0.), (200., 330., 10.)];
    // Up past max-height (480, 96vh of 500, at y 30) and held there.
    let batches: &[&[(f32, f32, f64)]] = &[
        &[(200., 320., 18.), (200., 260., 26.), (200., 160., 34.)],
        &[(200., 40., 42.), (200., -80., 50.), (200., -90., 58.)],
    ];
    let moves = released(&source, down, batches, Sent::Moves);
    let batched = released(&source, down, batches, Sent::Batched);
    assert_eq!(batched, moves);
}

#[test]
fn a_held_height_sample_does_not_lay_out_the_panel() {
    let mut p = boot(HEIGHT);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(200., 340., 0.).unwrap();
    p.pointer_move(200., 330., 10.).unwrap();
    let panel = id(&p, "panel");
    let before = p.host.layout_calls;
    assert!(!p.record_pan_sample(200., f32::NAN, 15.));
    assert!(p.record_pan_sample(200., 310., 18.));
    assert_eq!(p.host.layout_calls, before);
    assert_eq!(p.host.kernel().node(panel).unwrap().frame.height, 180.);
    p.pointer_move(200., 300., 26.).unwrap();
    assert_eq!(p.host.kernel().node(panel).unwrap().frame.height, 210.);
}

#[test]
fn a_held_height_sample_tracks_the_height_layout_can_show() {
    let padded = HEIGHT.replace("max-height=480", "padding-bottom=80");
    let flex = HEIGHT
        .replace("box width=400 height=500", "column width=400 height=220")
        .replace(
            r#"position="absolute" bottom=0"#,
            "min-height=0 flex-shrink=1",
        );
    let cases = [
        (padded, 340., 480.),
        (flex, 30., -90.),
        (HEIGHT.to_owned(), 340.3, 60.1),
    ];
    for (source, y, end) in cases {
        let down = [(200., y, 0.), (200., y - 10., 10.)];
        let points = [(200., end, 18.), (200., end + 5., 26.)];
        let moves = released(&source, down, &[&points], Sent::Moves);
        let batched = released(&source, down, &[&points], Sent::Batched);
        assert_eq!(batched, moves, "{source}");
    }
}

/// A sample between a batch's points records the travel a move to the same
/// point records, to the bit, as an `f64` difference of the points: a lift
/// there is then no new sample on either path.
#[test]
fn a_hold_sample_records_a_moves_travel_to_the_bit() {
    // Points whose `f32` difference rounds away from their `f64` one.
    for (source, down, at) in [
        (SWIPE, [(20.3, 40.1), (30.7, 40.1)], (101.9, 40.1)),
        (HEIGHT, [(200.3, 340.3), (200.3, 328.7)], (200.3, 60.1)),
        (TRANSFORM, [(280.3, 280.3), (270.7, 270.7)], (120.1, 120.1)),
    ] {
        assert_ne!(
            ((at.1 - down[0].1) as f64, (at.0 - down[0].0) as f64),
            (
                at.1 as f64 - down[0].1 as f64,
                at.0 as f64 - down[0].0 as f64
            ),
        );
        let sampled = |batched: bool| {
            let mut p = boot(source);
            p.set_pointer_kind(PointerKind::Touch);
            p.pointer_down(down[0].0, down[0].1, 0.).unwrap();
            p.pointer_move(down[1].0, down[1].1, 10.).unwrap();
            if batched {
                assert!(p.record_pan_sample(at.0, at.1, 18.), "{at:?}");
            } else {
                p.pointer_move_at(at.0, at.1, 18., 18.).unwrap();
            }
            let held = p.contact.as_ref().unwrap().hold.as_ref().unwrap();
            held.sampled.map(|(t, v)| (t, v.x.to_bits(), v.y.to_bits()))
        };
        assert_eq!(sampled(true), sampled(false), "{at:?}");
    }
}
