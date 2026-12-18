//! A symbol's `-exact-symbol-effect` through the presenter
//! (`paint/symbol_effect.rs`): what a commit starts, what a renewed row or a
//! replaced source forgets, what a kept row paints again, and where the
//! scale stands.
use super::super::kept_rows_tests::{Heard, Keeps};
use super::*;
use crate::presenter::fixtures::Rows;
use std::cell::RefCell;
use std::rc::Rc;

/// A black heart in a 100 by 100 box at (50, 50) on white, with `attrs`,
/// and buttons that change `taps` and `src`.
fn app(attrs: &str) -> String {
    format!(
        r##"component App
  state taps = 0
  state src = "symbol:heart-fill"
  action tap
    taps = taps + 1
  action untap
    taps = taps - 1
  action photo
    src = "photo.png"
  view
    column width=300 height=200 background-color="#ffffff"
      image `${{src}}` testId="heart" position="absolute" left=50 top=50 width=100 height=100 font-size=100 color="#000000" {attrs}
      button press=tap testId="tap" position="absolute" left=200 top=150
        text "Tap"
      button press=untap testId="untap" position="absolute" left=250 top=150
        text "Back"
      button press=photo testId="photo" position="absolute" left=200 top=100
        text "Photo"
"##
    )
}

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (300., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    p
}

fn tap(p: &mut Presenter<()>, name: &str) {
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id;
    p.tap(id).unwrap();
    p.run_commands(|| ());
}

/// A frame at `at`: the heart's dark ink's first and last columns (left of
/// the buttons), and the red channel at its box's centre (255 white, 0
/// black).
fn ink(p: &mut Presenter<()>, at: f64) -> ((u32, u32), u8) {
    p.clock(at);
    let pixels = p.frame();
    let dark = |x: u32, y: u32| pixels.pixel(x, y).unwrap().demultiply().red() < 128;
    let columns: Vec<u32> = (0..200).filter(|&x| (0..200).any(|y| dark(x, y))).collect();
    let centre = pixels.pixel(100, 100).unwrap().demultiply().red();
    let first = columns.first().copied().unwrap_or(0);
    ((first, columns.last().copied().unwrap_or(0)), centre)
}

#[test]
fn a_symbol_whose_source_becomes_a_picture_owes_no_frames() {
    let mut p = boot(&app(r#"-exact-symbol-effect="pulse""#));
    ink(&mut p, 100.);
    assert!(p.needs_animation_frame(), "a pulse runs while set");
    tap(&mut p, "photo");
    p.clock(200.);
    p.frame();
    assert!(!p.needs_animation_frame(), "a picture plays no effect");
}

/// A `symbol:` icon drawn from the app's own file plays as one drawn from a
/// path does, as on the web.
#[test]
fn a_file_backed_icon_plays_its_effect() {
    let mut p = boot(
        &app(r#"-exact-symbol-effect="pulse""#)
            .replace("symbol:heart-fill", "symbol:icon||0 0 24 24||heart.svg"),
    );
    p.clock(100.);
    p.frame();
    let moving = p.brush.symbol_effects.keys(100., false).count();
    assert_eq!(moving, 1, "its pulse runs while set");
}

#[test]
fn a_value_changed_and_changed_back_between_paints_still_plays() {
    let mut p = boot(&app(
        r#"-exact-symbol-effect="pulse" symbolEffectValue=`${taps}`"#,
    ));
    assert_eq!(ink(&mut p, 1000.).1, 0);
    tap(&mut p, "tap");
    tap(&mut p, "untap");
    // Halfway through its 2 s: at 30 %, white shows through 70 %.
    let half = ink(&mut p, 2000.).1;
    assert!((170..=186).contains(&half), "half {half}");
}

/// A tap's pulse runs to 2 s; a timer at 1 s, which the settle crosses,
/// plays it again, to 3 s.
#[test]
fn the_clock_settles_after_a_pulse_a_timer_started() {
    let source = app(r#"-exact-symbol-effect="pulse" symbolEffectValue=`${taps}`"#).replace(
        "  action tap\n",
        "  task bump mount\n    after(1000, tap)\n  action tap\n",
    );
    let mut p = boot(&source);
    tap(&mut p, "tap");
    p.frame();
    let reply = crate::agent::handle(&mut p, r#"{"op":"clock","settle":true}"#);
    assert!(reply.contains("\"clock\":3000"), "{reply}");
}

#[test]
fn the_scale_stands_on_the_transform_origin() {
    let mut p = boot(&app(
        r#"-exact-symbol-effect="scale" transform-origin="left top""#,
    ));
    let ((first, last), _) = ink(&mut p, 0.);
    let ((left, right), _) = ink(&mut p, 1000.);
    let at = |x: u32| 50. + (x as f32 - 50.) * 1.2;
    assert!((left as f32 - at(first)).abs() <= 2., "{first} → {left}");
    assert!((right as f32 - at(last)).abs() <= 2., "{last} → {right}");
}

#[test]
fn a_filtered_symbol_keeps_the_edges_its_scale_takes_past_its_box() {
    let mut p = boot(&app(
        r#"-exact-symbol-effect="scale" filter="grayscale(1)" object-fit="cover""#,
    ));
    let ((first, last), _) = ink(&mut p, 0.);
    let ((left, right), _) = ink(&mut p, 1000.);
    let (base, scaled) = ((last - first + 1) as f32, (right - left + 1) as f32);
    assert!(base * 1.2 > 102., "the glyph fills its box: {base}");
    assert!((scaled - base * 1.2).abs() <= 3., "{base} → {scaled}");
}

/// A scroller of two rows, the second holding the heart, on a painter that
/// keeps rows, and what the backend heard.
fn kept(attrs: &str) -> (Presenter<()>, Rc<RefCell<Heard>>) {
    let source = app(attrs).replace(
        "      image ",
        "      scroll width=300 height=200\n        column\n          box height=50 width=300\n          box height=150 width=300\n            image ",
    );
    let mut p = boot(&source.replace("position=\"absolute\" left=50 top=50 ", ""));
    let heard = Rc::new(RefCell::new(Heard::default()));
    p.brush.replace_backend(Box::new(Keeps {
        heard: heard.clone(),
        row: 0,
    }));
    p.frame();
    assert_eq!(begun(&heard), 2, "two kept rows");
    (p, heard)
}

/// How many rows were recorded since the last call.
fn begun(heard: &Rc<RefCell<Heard>>) -> usize {
    std::mem::take(&mut heard.borrow_mut().begun).len()
}

#[test]
fn a_kept_row_paints_a_pulse_at_rest_once_it_ends() {
    let (mut p, heard) = kept(r#"-exact-symbol-effect="pulse" symbolEffectValue=`${taps}`"#);
    p.clock(1000.);
    tap(&mut p, "tap");
    for at in [1000., 2000.] {
        p.clock(at);
        p.frame();
    }
    assert!(begun(&heard) > 0, "the heart's row while it pulses");
    // Past its end the row is drawn once more, undimmed, then kept.
    p.clock(3100.);
    p.frame();
    assert_eq!(begun(&heard), 1, "the pulse's last frame");
    p.clock(3200.);
    p.frame();
    assert_eq!(begun(&heard), 0, "kept at rest");
    assert!(!p.needs_animation_frame());
}

#[test]
fn a_kept_row_is_stilled_when_less_motion_is_asked_for() {
    let (mut p, heard) = kept(r#"-exact-symbol-effect="scale""#);
    for at in [100., 1000.] {
        p.clock(at);
        p.frame();
    }
    begun(&heard);
    let mut preferences = p.host().runner().viewport().preferences;
    preferences.reduced_motion = true;
    assert!(p.set_preferences(preferences).is_none());
    assert!(p.dirty() || p.needs_animation_frame(), "a frame is owed");
    p.frame();
    assert_eq!(begun(&heard), 1, "the scale is stilled");
}

#[test]
fn a_row_rebound_to_another_item_plays_nothing_for_its_value() {
    let source = r#"component App
  resource rows = rows() as shape number[]
  view
    list virtualized=true testId="list" width=200 height=300
      for x in rows key=x
        row height=50
          image "symbol:heart-fill" testId=`heart-${x}` width=40 height=40 -exact-symbol-effect="pulse" symbolEffectValue=`${x}`
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        Rows::Fixed(200),
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    assert_eq!(p.settle_collections(), None);
    p.host.runner_mut().set_row_reuse(true);
    p.frame();
    let k = p.host.kernel();
    let hearts: Vec<_> = (0..6)
        .map(|x| {
            let n = k
                .node_by_key(k.find_by_test_id(&format!("heart-{x}"))[0])
                .unwrap();
            (n.id, n.key, format!("heart-{x}"))
        })
        .collect();
    let list = k.node_by_key(k.find_by_test_id("list")[0]).unwrap().id;
    for top in [2000., 4000.] {
        p.scroll_to(list, (0., top)).unwrap();
        assert_eq!(p.settle_collections(), None);
        p.frame();
    }
    let k = p.host.kernel();
    assert!(
        hearts.iter().any(|(id, key, name)| k
            .node(*id)
            .is_some_and(|n| n.key == *key && n.props.str(PropId::TestId) != Some(name))),
        "a heart is rebound to another item"
    );
    assert!(!p.needs_animation_frame(), "a rebound row plays nothing");
}
