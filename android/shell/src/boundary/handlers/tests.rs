use super::*;
use crate::crossing::tests::reap_pending;
use std::collections::VecDeque;
use std::sync::mpsc::channel;
use std::thread;

mod events;
mod holders;

fn collect_motion(motion: MotionInput, records: &mut Vec<Input>) {
    match motion {
        MotionInput::Sample(input, _) => records.push(input),
        MotionInput::Moves(samples) => records.extend(samples.into_iter().map(Input::Pointer)),
        MotionInput::Cancel { at_ns, samples } => records.extend(
            samples
                .into_iter()
                .map(Input::Pointer)
                .chain([Input::Cancel { at_ns }]),
        ),
    }
}

const HOLDER: i64 = 1;
const STAMP: (u64, u64) = (800, 8);
// f32::MIN_POSITIVE is 2^-126, the smallest positive normal f32.
const TINY_DENSITY: f32 = f32::MIN_POSITIVE;

fn mounted() -> (Surface<u32>, FrameHandle<u32>) {
    mount(ShellCrossing::new())
}

fn mount<W: Send + 'static>(shell: ShellCrossing<W>) -> (Surface<W>, FrameHandle<W>) {
    let (main, frame) = shell.split();
    let report = Arc::new(|result| panic!("unexpected report: {result:?}"));
    let surface = Surface::open(main, || STAMP, report, |_| Ok(())).unwrap();
    (surface, frame)
}

fn window(surface: &mut Surface<u32>) -> WindowId {
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    surface.holders[&HOLDER].id.clone()
}

fn expected_facts() -> RawViewFacts {
    RawViewFacts {
        width_px: 100,
        height_px: 200,
        density: 2.0,
        status: Insets([0; 4]),
        navigation: Insets([0; 4]),
        caption: Insets([0; 4]),
        cutout: Insets([0; 4]),
    }
}

#[test]
fn refused_extent_keeps_the_owner_and_facts_for_a_valid_change() {
    let (mut surface, mut frame) = mounted();
    surface.insets([[4, 6, 8, 10]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    for (width, height, density) in [
        (0, 200, 2.0),
        (100, 0, 2.0),
        (8193, 200, 2.0),
        (100, 8193, 2.0),
        (1, 1, f32::MIN_POSITIVE),
        (100, 200, 0.0),
    ] {
        let expected = if valid_extent([width as u32, height as u32]) {
            Err(ExtentRefusal::Projection)
        } else {
            Err(ExtentRefusal::UnsupportedExtent)
        };
        assert_eq!(
            surface.changed(HOLDER, width, height, density, STAMP.0),
            expected
        );
        assert!(surface.created.is_some(), "{width} × {height} at {density}");
        assert!(surface.window.is_none());
        let refused = frame.drain();
        assert!(refused.window.is_none() && refused.facts.is_none());
    }

    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let accepted = frame.drain();
    let owner = accepted.window.unwrap();
    assert_eq!(*owner.owner(), 17);
    assert_eq!(owner.opened_at_ns(), STAMP.0);
    assert_eq!(
        accepted.facts,
        Some((
            owner.id(),
            RawViewFacts {
                status: Insets([4, 6, 8, 10]),
                navigation: Insets([4, 6, 8, 10]),
                caption: Insets([4, 6, 8, 10]),
                cutout: Insets([4, 6, 8, 10]),
                ..expected_facts()
            }
        ))
    );
}

fn first_extent_case(
    report: impl Fn(&mut Surface<u32>, i32, i32, f32) -> Result<(), ExtentRefusal>,
) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    let staged = surface.created.unwrap();
    for _ in 0..2 {
        if report(&mut surface, 8193, 200, 2.0) != Err(ExtentRefusal::UnsupportedExtent) {
            return Err("the unsupported first extent did not return its refusal");
        }
        assert_eq!(surface.created.as_ref(), Some(&staged));
        assert!(surface.window.is_none());
        let refused = frame.drain();
        assert!(refused.facts.is_none() && refused.window.is_none());
    }
    report(&mut surface, 100, 200, 2.0).unwrap();
    let batch = frame.drain();
    let owner = batch.window.unwrap();
    assert_eq!((*owner.owner(), owner.opened_at_ns()), (17, STAMP.0));
    assert_eq!(batch.facts, Some((owner.id(), expected_facts())));
    Ok(())
}

#[test]
fn an_unsupported_first_extent_refuses_without_consuming_the_owner() {
    first_extent_case(|surface, w, h, density| surface.changed(HOLDER, w, h, density, STAMP.0))
        .unwrap();
}

#[test]
fn seeded_swallowing_the_first_extent_refusal_is_detected() {
    let refusal = first_extent_case(|surface, width, height, density| {
        match surface.changed(HOLDER, width, height, density, STAMP.0) {
            Err(ExtentRefusal::UnsupportedExtent) => Ok(()),
            result => result,
        }
    })
    .unwrap_err();
    assert_eq!(
        refusal,
        "the unsupported first extent did not return its refusal"
    );
}

#[test]
fn corrected_insets_admit_the_pending_extent_without_another_holder_change() {
    let (mut surface, mut frame) = mounted();
    let density = TINY_DENSITY;
    assert!((1.0 / density).is_finite());
    assert!((4.0 / density).is_infinite());
    surface.created(HOLDER, Some(17), STAMP);
    surface.insets([[4, 0, 0, 0]; 4], 1.0, STAMP.0).unwrap();
    assert_eq!(
        surface.changed(HOLDER, 1, 1, density, STAMP.0),
        Err(ExtentRefusal::Projection)
    );
    let refused = frame.drain();
    assert!(refused.window.is_none() && refused.facts.is_none());

    surface.insets([[0; 4]; 4], density, STAMP.0).unwrap();
    let accepted = frame.drain();
    let owner = accepted
        .window
        .expect("insets should admit the pending extent");
    assert_eq!((*owner.owner(), owner.opened_at_ns()), (17, STAMP.0));
    assert_eq!(
        accepted.facts,
        Some((
            owner.id(),
            RawViewFacts {
                width_px: 1,
                height_px: 1,
                density,
                ..expected_facts()
            }
        ))
    );
    assert!(frame.drain().facts.is_none());
}

#[test]
fn corrected_insets_publish_the_latest_extent_for_an_active_holder() {
    let (mut surface, mut frame) = mounted();
    surface.insets([[4, 0, 0, 0]; 4], 1.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    surface.changed(HOLDER, 2, 2, 1.0, STAMP.0).unwrap();
    let initial = frame.drain();
    let owner = initial.window.unwrap();
    assert_eq!(initial.facts.unwrap().1.derive().unwrap().pixels, [2, 2]);

    let density = TINY_DENSITY;
    assert_eq!(
        surface.changed(HOLDER, 1, 1, density, STAMP.0),
        Err(ExtentRefusal::Projection)
    );
    let refused = frame.drain();
    assert!(refused.facts.is_none() && refused.window.is_none());
    surface.insets([[0; 4]; 4], density, STAMP.0).unwrap();
    let corrected = frame.drain();
    assert!(corrected.window.is_none());
    let (id, facts) = corrected.facts.unwrap();
    assert_eq!(id, owner.id());
    assert_eq!(facts.density, density);
    let facts = facts.derive().unwrap();
    assert_eq!(facts.pixels, [1, 1]);
    assert_eq!(facts.safe_area, [0.0; 4]);
    assert!(frame.drain().facts.is_none());
}

fn pending_extent(
    width: i32,
    height: i32,
    changed: impl FnOnce(&mut Surface<u32>) -> Result<(), ExtentRefusal>,
) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    surface.created(HOLDER, Some(17), STAMP);
    assert_eq!(
        surface.changed(HOLDER, 100, 200, 0.0, STAMP.0),
        Err(ExtentRefusal::Projection)
    );
    let result = changed(&mut surface);
    let refused = frame.drain();
    if refused.window.is_some() || refused.facts.is_some() {
        return Err("unsupported report published a stale extent");
    }
    assert_eq!(result, Err(ExtentRefusal::UnsupportedExtent));
    surface
        .insets([[2, 4, 6, 8], [0; 4], [0; 4], [0; 4]], 2.0, STAMP.0)
        .unwrap();
    let refused = frame.drain();
    assert!(refused.window.is_none() && refused.facts.is_none());

    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let batch = frame.drain();
    let owner = batch.window.unwrap();
    assert_eq!((*owner.owner(), owner.opened_at_ns()), (17, STAMP.0));
    assert_eq!(
        batch.facts,
        Some((
            owner.id(),
            RawViewFacts {
                status: Insets([2, 4, 6, 8]),
                ..expected_facts()
            }
        )),
        "{width} x {height}"
    );
    Ok(())
}

#[test]
fn an_unsupported_pending_extent_cannot_open_with_stale_dimensions() {
    for (width, height) in [(0, 200), (100, 0), (8193, 200), (100, 8193)] {
        pending_extent(width, height, |surface| {
            surface.changed(HOLDER, width, height, 2.0, STAMP.0)
        })
        .unwrap();
    }
}

#[test]
fn seeded_retrying_stale_pending_dimensions_is_refused() {
    let reason = pending_extent(8193, 200, |surface| {
        surface.publish_facts(HOLDER, expected_facts(), STAMP.0);
        Ok(())
    })
    .unwrap_err();
    assert_eq!(reason, "unsupported report published a stale extent");
}

#[test]
fn seeded_negative_holder_sides_preserve_pointer_scale_and_published_facts() {
    let (mut surface, mut frame) = focused();
    let id = window(&mut surface);
    let initial = frame.drain();
    let _owner = initial.window.unwrap();
    assert_eq!(initial.facts, Some((id.clone(), expected_facts())));

    for (index, (width, height)) in [(-1, 200), (100, -1), (8193, 200)].into_iter().enumerate() {
        let changed = surface.changed(HOLDER, width, height, 4.0, STAMP.0);
        assert!(changed.is_err());
        assert!(motion(
            MotionAction::new(if index == 0 { 0 } else { 5 }, 0, 0),
            93,
            [(index as i32, 100.0, 60.0)].into_iter(),
            |motion| surface.main.post_motion(motion),
        ));
        let batch = frame.drain();
        let [Input::Pointer(sample)] = batch.inputs.into_iter().collect::<Vec<_>>()[..] else {
            panic!("expected one touch after {width} × {height}");
        };
        assert!(batch.facts.is_none());
        assert_eq!(sample.points(), [50.0, 30.0], "after {width} × {height}");
    }
}

fn points_after_refused_facts(
    replace: bool,
    report: impl FnOnce(&mut Surface<u32>),
) -> Option<[f32; 2]> {
    let (mut surface, mut frame) = focused();
    let id = window(&mut surface);
    let initial = frame.drain();
    let owner = initial.window.unwrap();
    assert_eq!(initial.facts, Some((id, expected_facts())));
    if replace {
        drop(owner);
        assert_eq!(surface.destroyed(HOLDER, 900), Some(WaitOutcome::Completed));
        surface.created(HOLDER, Some(29), (910, 91));
    }

    report(&mut surface);
    let admitted = motion(
        MotionAction::new(0, 0, 0),
        93,
        [(7, 100.0, 60.0)].into_iter(),
        |motion| surface.main.post_motion(motion),
    );
    let batch = frame.drain();
    assert!(batch.facts.is_none() && batch.window.is_none());
    if !admitted {
        assert!(batch.inputs.is_empty());
        return None;
    }
    let [Input::Pointer(sample)] = batch.inputs.into_iter().collect::<Vec<_>>()[..] else {
        panic!("expected one touch after the refused view facts");
    };
    Some(sample.points())
}

#[test]
fn overflowed_view_facts_preserve_the_pointer_scale() {
    assert_eq!(
        points_after_refused_facts(false, |surface| {
            assert_eq!(
                surface.changed(HOLDER, 100, 200, TINY_DENSITY, STAMP.0),
                Err(ExtentRefusal::Projection)
            );
        }),
        Some([50.0, 30.0]),
    );
    assert_eq!(
        points_after_refused_facts(false, |surface| assert_eq!(
            surface.insets([[0; 4]; 4], TINY_DENSITY, STAMP.0),
            Err(InsetRefusal::Projection)
        )),
        Some([50.0, 30.0]),
    );
}

#[test]
fn refused_replacement_holder_facts_preserve_the_pointer_scale() {
    assert_eq!(
        points_after_refused_facts(true, |surface| {
            assert_eq!(
                surface.changed(HOLDER, 100, 200, TINY_DENSITY, STAMP.0),
                Err(ExtentRefusal::Projection)
            );
        }),
        Some([50.0, 30.0]),
    );
}

#[test]
fn seeded_unpublished_density_refuses_a_previously_valid_touch() {
    for replace in [false, true] {
        assert_eq!(
            points_after_refused_facts(replace, |surface| {
                surface.main.update_input_density(TINY_DENSITY);
                assert_eq!(
                    surface.changed(HOLDER, 100, 200, TINY_DENSITY, STAMP.0),
                    Err(ExtentRefusal::Projection)
                );
            }),
            None,
        );
    }
}

#[test]
fn seeded_negative_insets_preserve_every_published_side_and_the_density() {
    let (mut surface, mut frame) = mounted();
    let id = window(&mut surface);
    let owner = frame.drain().window.unwrap();
    let insets = [
        [2, 4, 6, 8],
        [10, 12, 14, 16],
        [18, 20, 22, 24],
        [26, 28, 30, 32],
    ];
    surface.insets(insets, 2.0, STAMP.0).unwrap();
    let previous = frame.drain().facts.unwrap().1;
    for rectangle in 0..4 {
        for side in 0..4 {
            let mut refused = [[1; 4]; 4];
            refused[rectangle][side] = -1;
            assert!(
                surface.insets(refused, 4.0, STAMP.0).is_err(),
                "rectangle {rectangle}, side {side}"
            );
            assert!(frame.drain().facts.is_none());
            assert_eq!(surface.reported, previous);
        }
    }
    surface.changed(HOLDER, 101, 200, 2.0, STAMP.0).unwrap();
    assert_eq!(
        frame.drain().facts,
        Some((
            id,
            RawViewFacts {
                width_px: 101,
                ..previous
            }
        ))
    );
    assert!(!owner.end_requested());
}

fn inset_density_in_gap(stage_replacement: bool, touch: impl FnOnce(&Surface<u32>)) -> [f32; 2] {
    let (mut surface, mut frame) = mounted();
    window(&mut surface);
    assert_eq!(
        reap_pending(&mut frame, || surface.destroyed(HOLDER, 900)),
        Some(WaitOutcome::Completed)
    );
    surface.main.lifecycle(Lifecycle::Resume, 910, 91);
    surface
        .main
        .lifecycle(Lifecycle::WindowFocus(true), 920, 92);
    assert_eq!(
        frame.drain().inputs,
        [Input::Focus {
            focused: true,
            at_ns: 92,
            wall_ns: 920,
        }]
    );

    if stage_replacement {
        surface.created(HOLDER + 1, Some(29), (925, 92));
    }
    surface.insets([[0; 4]; 4], 4.0, STAMP.0).unwrap();
    assert_eq!(
        surface.insets([[0; 4]; 4], f32::NAN, STAMP.0),
        Err(InsetRefusal::Projection)
    );
    touch(&surface);
    assert!(motion(
        MotionAction::new(0, 0, 0),
        93,
        [(7, 100.0, 60.0)].into_iter(),
        |motion| surface.main.post_motion(motion)
    ));
    let batch = frame.drain();
    assert!(batch.window.is_none() && batch.facts.is_none());
    let [Input::Pointer(sample)] = batch.inputs.into_iter().collect::<Vec<_>>()[..] else {
        panic!("expected one touch during the holder gap");
    };
    assert_eq!(
        (sample.id, sample.at_ns, sample.phase),
        (7, 93, Phase::Down)
    );
    sample.points()
}

fn gap_touch_points(extent: [i32; 2], report: impl FnOnce(&mut Surface<u32>)) -> Option<[f32; 2]> {
    let (mut surface, mut frame) = focused();
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    surface.changed(HOLDER, 1, 1, 2.0, STAMP.0).unwrap();
    let owner = frame.drain().window.unwrap();
    surface
        .changed(HOLDER, extent[0], extent[1], 2.0, STAMP.0)
        .unwrap();
    drop(owner);
    assert_eq!(surface.destroyed(HOLDER, 900), Some(WaitOutcome::Completed));
    report(&mut surface);
    let admitted = motion(
        MotionAction::new(0, 0, 0),
        93,
        [(7, 100.0, 60.0)].into_iter(),
        |motion| surface.main.post_motion(motion),
    );
    let batch = frame.drain();
    assert!(batch.window.is_none() && batch.facts.is_none());
    if !admitted {
        assert!(batch.inputs.is_empty());
        return None;
    }
    let [Input::Pointer(sample)] = batch.inputs.into_iter().collect::<Vec<_>>()[..] else {
        panic!("expected one touch during the holder gap");
    };
    Some(sample.points())
}

#[test]
fn inset_density_updates_touch_scale_in_the_holder_gap() {
    for staged in [false, true] {
        assert_eq!(inset_density_in_gap(staged, |_| {}), [25.0, 15.0]);
    }
}

#[test]
fn seeded_retaining_the_old_density_in_the_staged_gap_distorts_touch() {
    assert_eq!(
        inset_density_in_gap(true, |surface| surface.main.update_input_density(2.0)),
        [50.0, 30.0]
    );
}

#[test]
fn holder_gap_rejects_density_that_overflows_the_last_extent_or_incoming_insets() {
    for (extent, left) in [([100, 200], 4), ([100, 200], 0), ([1, 1], 4)] {
        assert_eq!(
            gap_touch_points(extent, |surface| {
                let previous = surface.reported;
                assert_eq!(
                    surface.insets(
                        [[left, 0, 0, 0], [0; 4], [0; 4], [0; 4]],
                        TINY_DENSITY,
                        STAMP.0
                    ),
                    Err(InsetRefusal::Projection)
                );
                assert_eq!(surface.reported, previous);
            }),
            Some([50.0, 30.0]),
            "last extent {extent:?}, incoming inset {left}"
        );
    }
}

#[test]
fn seeded_density_only_validation_refuses_a_previously_valid_gap_touch() {
    assert_eq!(
        gap_touch_points([100, 200], |surface| {
            surface.main.update_input_density(TINY_DENSITY);
        }),
        None
    );
}

fn tiny_density_gap() -> (Surface<u32>, FrameHandle<u32>) {
    let (mut surface, mut frame) = focused();
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    surface.changed(HOLDER, 1, 1, 2.0, STAMP.0).unwrap();
    drop(frame.drain().window.unwrap());
    assert_eq!(surface.destroyed(HOLDER, 900), Some(WaitOutcome::Completed));
    surface.insets([[0; 4]; 4], TINY_DENSITY, STAMP.0).unwrap();
    assert_eq!(surface.reported.density, TINY_DENSITY);
    (surface, frame)
}

fn tiny_density_touch(surface: &Surface<u32>, phase: Phase, at_ns: u64, xy: [f32; 2]) -> bool {
    surface.main.input(Input::Pointer(PointerSample {
        id: 17,
        phase,
        at_ns,
        x_px: xy[0],
        y_px: xy[1],
        density: 1.0,
        primary: false,
    }))
}

#[test]
fn down_and_move_refuse_nonfinite_projected_coordinates() {
    assert_eq!(TINY_DENSITY, 2.0_f32.powi(-126));
    assert!((1.0 / TINY_DENSITY).is_finite());
    assert!((4.0 / TINY_DENSITY).is_infinite());
    let (surface, mut frame) = tiny_density_gap();
    for xy in [[4.0, 1.0], [1.0, 4.0]] {
        assert!(
            !tiny_density_touch(&surface, Phase::Down, 10, xy),
            "admitted overflowing down {xy:?}"
        );
    }
    assert!(tiny_density_touch(&surface, Phase::Down, 11, [1.0; 2]));
    assert!(tiny_density_touch(&surface, Phase::Move, 12, [0.5; 2]));
    for xy in [[4.0, 1.0], [1.0, 4.0]] {
        assert!(
            !tiny_density_touch(&surface, Phase::Move, 13, xy),
            "admitted overflowing move {xy:?}"
        );
    }
    let batch = frame.drain();
    assert_eq!(batch.inputs.len(), 2);
    let Input::Pointer(sample) = batch.inputs[1] else {
        panic!("expected the valid move")
    };
    assert_eq!(
        (sample.phase, sample.at_ns, sample.points()),
        (Phase::Move, 12, [0.5 / TINY_DENSITY; 2])
    );
    assert!(frame.drain().inputs.is_empty());
}

#[test]
fn nonfinite_terminal_touch_releases_at_the_last_valid_position() {
    for phase in [Phase::Up, Phase::Cancel] {
        let (surface, mut frame) = tiny_density_gap();
        assert!(tiny_density_touch(&surface, Phase::Down, 10, [1.0; 2]));
        assert!(tiny_density_touch(&surface, Phase::Move, 11, [0.5, 0.25]));
        let batch = frame.drain();
        assert_eq!(batch.inputs.len(), 2);
        assert!(tiny_density_touch(&surface, phase, 12, [4.0, 1.0]));
        assert!(!tiny_density_touch(&surface, phase, 13, [1.0; 2]));
        let batch = frame.drain();
        assert_eq!(batch.inputs.len(), 1);
        let Input::Pointer(sample) = batch.inputs[0] else {
            panic!("expected the terminal touch")
        };
        assert_eq!((sample.id, sample.phase, sample.at_ns), (17, phase, 12));
        assert_eq!(sample.points(), [0.5 / TINY_DENSITY, 0.25 / TINY_DENSITY]);
        assert!(tiny_density_touch(&surface, Phase::Down, 14, [1.0; 2]));
    }
}

#[test]
fn a_replacement_inherits_insets_from_a_holder_that_never_published() {
    let (mut surface, mut frame) = mounted();
    surface.created(HOLDER, Some(17), STAMP);
    let status = Insets([0, 20, 0, 0]);
    surface
        .insets([[0, 20, 0, 0], [0; 4], [0; 4], [0; 4]], 2.0, STAMP.0)
        .unwrap();
    assert_eq!(
        surface.changed(HOLDER, 0, 200, 2.0, STAMP.0),
        Err(ExtentRefusal::UnsupportedExtent)
    );
    assert_eq!(
        reap_pending(&mut frame, || surface.destroyed(HOLDER, 900)),
        Some(WaitOutcome::Completed)
    );
    let gap = frame.drain();
    assert!(gap.window.is_none() && gap.facts.is_none());

    surface.created(HOLDER, Some(23), (1000, 10));
    assert!(frame.drain().window.is_none());
    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let replacement = frame.drain();
    let owner = replacement.window.unwrap();
    assert_eq!((*owner.owner(), owner.opened_at_ns()), (23, 1000));
    let (id, facts) = replacement.facts.unwrap();
    assert_eq!(id, owner.id());
    assert_eq!(
        facts,
        RawViewFacts {
            status,
            ..expected_facts()
        }
    );
    assert_eq!(facts.derive().unwrap().safe_area, [0.0, 10.0, 0.0, 0.0]);
}

#[test]
fn destroying_after_zero_width_releases_the_pending_owner_on_the_frame() {
    struct Owner(std::sync::mpsc::Sender<u32>);
    impl Drop for Owner {
        fn drop(&mut self) {
            let _ = self.0.send(17);
        }
    }

    let (mut surface, mut frame) = mount(ShellCrossing::new());
    let (sent, released) = channel();
    surface.created(HOLDER, Some(Owner(sent)), STAMP);
    assert_eq!(
        surface.changed(HOLDER, 0, 200, 2.0, STAMP.0),
        Err(ExtentRefusal::UnsupportedExtent)
    );
    assert!(surface.created.is_some());
    assert!(released.try_recv().is_err());
    assert_eq!(
        reap_pending(&mut frame, || surface.destroyed(HOLDER, 900)),
        Some(WaitOutcome::Completed)
    );
    assert_eq!(released.try_recv().unwrap(), 17);
    assert!(surface.created.is_none());
    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let batch = frame.drain();
    assert!(batch.window.is_none() && batch.facts.is_none());
}

fn null_window_case(acquire_null: impl FnOnce(&mut Surface<u32>)) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::new().split();
    let callback_main = MainHandle(main.0.clone());
    let (sent, received) = channel();
    let report = Arc::new(move |status| {
        let accepted = callback_main.lifecycle(Lifecycle::Start, 900, 9);
        sent.send((accepted, status)).unwrap();
    });
    let mut surface = Surface::open(main, || STAMP, report, |_| Ok(())).unwrap();
    surface.created(HOLDER, Some(17), (700, 7));
    acquire_null(&mut surface);
    let (accepted, status) = received.try_recv().unwrap();
    if accepted {
        return Err("null window was reported before the crossing closed");
    }
    surface.created(HOLDER, None, (900, 9));
    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let batch = frame.drain();
    assert_eq!(
        batch.lifecycle,
        [StampedLifecycle {
            edge: Lifecycle::Destroy,
            at_ns: STAMP.0,
            input_ns: STAMP.1,
        }]
    );
    assert!(surface.created.is_none());
    assert!(batch.window.is_none() && batch.facts.is_none());
    assert_eq!(status, Err("Restore the Android display surface.".into()));
    assert!(received.try_recv().is_err());
    Ok(())
}

#[test]
fn a_null_native_window_closes_the_crossing_before_reporting_to_its_activity() {
    null_window_case(|surface| surface.created(HOLDER, None, STAMP)).unwrap();
}

#[test]
fn seeded_null_window_reports_without_closing_the_crossing() {
    let reason = null_window_case(|surface| {
        let report = surface.report.take().unwrap();
        surface.created = None;
        report(Err("Restore the Android display surface.".into()));
    })
    .unwrap_err();
    assert_eq!(
        reason,
        "null window was reported before the crossing closed"
    );
    println!("{reason}");
}

fn holder_end_case(stamps: (u64, u64)) -> Option<u64> {
    let (mut surface, mut frame) = mount(ShellCrossing::with_bound(std::time::Duration::ZERO));
    window(&mut surface);
    assert!(surface.main.lifecycle(Lifecycle::Resume, 600, 6));
    assert!(surface.main.lifecycle(Lifecycle::WindowFocus(true), 700, 7));
    let old = frame.drain().window.unwrap();
    // Each down consumes one slot and reserves another for its release.
    let mut sample = motion_sample();
    for id in 0..32 {
        sample.id = id;
        sample.primary = id == 0;
        assert!(surface.main.input(Input::Pointer(sample)));
    }
    assert_eq!(old.opened_at_ns(), STAMP.0);
    assert_eq!(
        surface.destroyed_at(HOLDER, stamps),
        Some(WaitOutcome::TimedOut)
    );
    let mut inputs = frame.drain().inputs;
    assert_eq!(inputs.len(), 33);
    assert_eq!(inputs.pop_back(), Some(Input::Cancel { at_ns: stamps.1 }));
    sample.phase = Phase::Move;
    assert!(!surface.main.input(Input::Pointer(sample)));
    surface.created(HOLDER, Some(18), (1300, 13));
    surface.changed(HOLDER, 200, 300, 3.0, STAMP.0).unwrap();
    assert_eq!(
        surface.main.surface_destroyed(&old.id(), 1500),
        WaitOutcome::TimedOut
    );

    let new = frame.drain().window.unwrap();
    assert_eq!(new.opened_at_ns(), 1300);
    assert_eq!(*new.owner(), 18);
    assert_eq!(new.end_requested_at_ns(), None);
    old.end_requested_at_ns()
}

#[test]
fn stalled_frame_sees_the_holder_end_and_replacement_creation_times() {
    assert_eq!(holder_end_case((900, 9)), Some(900));
}

#[test]
fn seeded_zero_holder_end_stamp() {
    assert_eq!(holder_end_case((0, 900)), Some(0));
}

fn stamp_case(
    name: &str,
    handler: fn(&MainHandle<u32>, Lifecycle, u64, u64) -> bool,
    edge: Lifecycle,
) -> Result<(), String> {
    let (surface, mut frame) = mounted();
    let expected = match name {
        "nativeStart" => Lifecycle::Start,
        "nativeStop" => Lifecycle::Stop,
        "nativePause" => Lifecycle::Pause,
        "nativeResume" => Lifecycle::Resume,
        "nativeDestroy" => Lifecycle::Destroy,
        "nativeWindowFocus" => Lifecycle::WindowFocus(true),
        "nativeTrimMemory" => Lifecycle::TrimMemory(41),
        _ => panic!("missing expected {name} record"),
    };
    surface.main.lifecycle(Lifecycle::Resume, 700, 7);
    frame.drain();
    assert!(handler(&surface.main, edge, STAMP.0, STAMP.1), "{name}");
    let batch = frame.drain();
    if batch.lifecycle
        != [StampedLifecycle {
            edge: expected,
            at_ns: STAMP.0,
            input_ns: STAMP.1,
        }]
    {
        return Err(format!("{name} delivered {:?}", batch.lifecycle));
    }
    let focus = Input::Focus {
        focused: true,
        at_ns: STAMP.1,
        wall_ns: STAMP.0,
    };
    if expected == Lifecycle::WindowFocus(true) {
        assert_eq!(batch.inputs, [focus], "{name}");
    } else {
        assert!(batch.inputs.is_empty(), "{name}");
    }
    if expected == Lifecycle::Destroy {
        assert!(!surface.main.lifecycle(Lifecycle::Start, 900, 9));
    }
    Ok(())
}

fn motion_sample() -> PointerSample {
    PointerSample {
        id: 17,
        phase: Phase::Down,
        at_ns: STAMP.1,
        x_px: 12.5,
        y_px: 43.25,
        density: 1.0,
        primary: true,
    }
}

fn key_sample() -> Input {
    Input::Key(KeySample {
        device: 19,
        code: 29,
        scan_code: 71,
        phase: Phase::Down,
        at_ns: STAMP.1,
        repeat_count: 0,
    })
}

fn focused() -> (Surface<u32>, FrameHandle<u32>) {
    let (surface, mut frame) = mounted();
    surface.main.lifecycle(Lifecycle::Resume, 600, 6);
    surface.main.lifecycle(Lifecycle::WindowFocus(true), 700, 7);
    frame.drain();
    (surface, frame)
}

fn event_case(name: &str, decode: impl FnOnce(&MainHandle<u32>) -> bool) -> Result<(), String> {
    let expected = match name {
        "nativeTouch" => Input::Pointer(motion_sample()),
        "nativeKey" => key_sample(),
        _ => panic!("missing expected {name} record"),
    };
    let (surface, mut frame) = focused();
    assert!(decode(&surface.main), "{name}");
    let actual = frame.drain().inputs;
    (actual == [expected])
        .then_some(())
        .ok_or_else(|| format!("{name} delivered {actual:?}"))
}

fn extent_case(
    name: &str,
    changed: impl Fn(&mut Surface<u32>, i64, i32, i32, i32, f32) -> Result<(), ExtentRefusal>,
) -> Result<(), String> {
    let (mut surface, mut frame) = mounted();
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    for (width, height) in [(-1, 200), (100, -1)] {
        assert!(changed(&mut surface, HOLDER, 7, width, height, 2.0).is_err());
        let refused = frame.drain();
        assert!(refused.facts.is_none() && refused.window.is_none());
    }
    changed(&mut surface, HOLDER, 7, 100, 200, 2.0).unwrap();
    let batch = frame.drain();
    let window = batch.window.unwrap();
    assert_eq!((*window.owner(), window.opened_at_ns()), (17, STAMP.0));
    if batch.facts != Some((window.id(), expected_facts())) {
        return Err(format!("{name} delivered {:?}", batch.facts));
    }
    Ok(())
}

macro_rules! fixture_extent {
    ($name:ident, $handler:ident, ($($parameters:tt)*), ($($arguments:tt)*)) => {
        #[allow(non_snake_case)]
        fn $name(
            surface: &mut Surface<u32>,
            $($parameters)*
        ) -> Result<(), ExtentRefusal> {
            surface.$handler($($arguments)*, STAMP.0)
        }
    };
}

#[test]
fn seeded_swapped_extent_arguments_publish_the_wrong_axes() {
    macro_rules! swapped_extent {
        ($name:ident, $handler:ident,
            ($holder:ident: i64, $format:ident: i32, $width:ident: i32, $height:ident: i32, $density:ident: f32),
            $arguments:tt) => {
            fixture_extent!(
                $name,
                $handler,
                ($holder: i64, $format: i32, $height: i32, $width: i32, $density: f32),
                $arguments
            );
        };
    }
    extent_entry!(swapped_extent, nativeSurfaceChanged, changed);
    let reason = extent_case("nativeSurfaceChanged", nativeSurfaceChanged).unwrap_err();
    println!("{reason}");
    assert!(reason.contains("width_px: 200, height_px: 100"), "{reason}");
}

macro_rules! verify {
    ($name:ident, fingerprint($handler:ident)) => {
        assert_eq!(
            $handler(),
            crate::boundary::BOUNDARY_FINGERPRINT,
            stringify!($name)
        );
    };
    ($name:ident, mount($handler:ident)) => {{
        let (main, mut frame) = ShellCrossing::<u32>::new().split();
        let (sent, received) = channel();
        let report = Arc::new(move |event| sent.send(event).unwrap());
        let refused = Surface::$handler(
            main,
            || STAMP,
            report,
            |_| Err("Choose a supported game.".into()),
        );
        assert!(refused.is_none(), stringify!($name));
        assert_eq!(
            received.try_recv().unwrap(),
            Err("Choose a supported game.".into())
        );
        assert!(received.try_recv().is_err());
        assert_eq!(
            frame.drain().lifecycle,
            [StampedLifecycle {
                edge: Lifecycle::Destroy,
                at_ns: STAMP.0,
                input_ns: STAMP.1,
            }]
        );
    }};
    ($name:ident, surface($handler:ident)) => {{
        let (mut surface, mut frame) = mounted();
        surface.$handler(HOLDER, Some(17), STAMP);
        assert!(frame.drain().window.is_none(), stringify!($name));
        surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
        surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
        assert_eq!(
            *frame.drain().window.unwrap().owner(),
            17,
            stringify!($name)
        );
    }};
    ($name:ident, extent($handler:ident)) => {{
        extent_entry!(fixture_extent, $name, $handler);
        extent_case(stringify!($name), $name).unwrap();
    }};
    ($name:ident, holder($handler:ident)) => {{
        let (mut surface, mut frame) = mounted();
        window(&mut surface);
        assert_eq!(
            reap_pending(&mut frame, || surface.$handler(HOLDER, STAMP)),
            Some(WaitOutcome::Completed),
            stringify!($name)
        );
        let batch = frame.drain();
        assert!(
            batch.window.is_none() && batch.facts.is_none(),
            stringify!($name)
        );
    }};
    ($name:ident, insets($handler:ident)) => {{
        let (mut surface, mut frame) = mounted();
        let id = window(&mut surface);
        let sides = [[0, 40, 0, 0], [0, 0, 0, 30], [0, 20, 0, 0], [10, 0, 8, 0]];
        surface.$handler(sides, 4.0, STAMP.0).unwrap();
        let [status, navigation, caption, cutout] =
            sides.map(|sides| Insets(sides.map(|side| side as u32)));
        assert_eq!(
            frame.drain().facts,
            Some((
                id,
                RawViewFacts {
                    status,
                    navigation,
                    caption,
                    cutout,
                    density: 4.0,
                    ..expected_facts()
                }
            )),
            stringify!($name)
        );
    }};
    ($name:ident, stamp($handler:ident, $edge:expr)) => {
        stamp_case(stringify!($name), MainHandle::$handler, $edge).unwrap();
    };
    ($name:ident, close($handler:ident, $edge:expr)) => {
        verify!($name, stamp($handler, $edge));
    };
    (nativeWindowFocus, stamp($handler:ident, $edge:expr, $arg:ident: $ty:ty)) => {{
        let $arg = true;
        verify!(nativeWindowFocus, stamp($handler, $edge));
    }};
    (nativeTrimMemory, stamp($handler:ident, $edge:expr, $arg:ident: $ty:ty)) => {{
        let $arg = 41;
        verify!(nativeTrimMemory, stamp($handler, $edge));
    }};
    ($name:ident, event($handler:ident, motion)) => {
        event_case(stringify!($name), |main| {
            events::touch(|motion| main.$handler(motion))
        })
        .unwrap();
    };
    ($name:ident, event($handler:ident, key)) => {
        event_case(stringify!($name), |main| {
            events::key(|input| main.$handler(input))
        })
        .unwrap();
    };
}

#[test]
fn registered_handlers_deliver_each_named_record() {
    macro_rules! run {
        ($($name:ident, $sig:literal, $params:literal, $units:literal, $adapter:ident($($data:tt)*);)*) => {
            $(verify!($name, $adapter($($data)*));)*
        };
    }
    boundary!(run);
}

fn fresh_touch(kind: i32) -> Result<(), &'static str> {
    let (surface, mut frame) = focused();
    let post = |kind, at_ns, id, x_px| {
        motion(
            MotionAction::new(kind, 0, 0),
            at_ns,
            [(id, x_px, 5.0)].into_iter(),
            |motion| surface.main.post_motion(motion),
        )
    };
    let sample = |id, phase, at_ns, x_px, primary| {
        Input::Pointer(PointerSample {
            id,
            phase,
            at_ns,
            x_px,
            y_px: 5.0,
            density: 1.0,
            primary,
        })
    };
    assert!(post(0, 10, 0, 1.0));
    assert!(post(5, 11, 1, 2.0));
    assert_eq!(
        frame.drain().inputs,
        [
            sample(0, Phase::Down, 10, 1.0, true),
            sample(1, Phase::Down, 11, 2.0, false)
        ]
    );
    if !post(kind, 12, 0, 3.0) {
        return Err("stale pointer blocked the new gesture");
    }
    assert!(!post(1, 13, 1, 2.0), "the secondary stale pointer survived");
    assert!(post(2, 14, 0, 4.0));
    assert!(post(1, 15, 0, 5.0));
    assert_eq!(
        frame.drain().inputs,
        [
            Input::Cancel { at_ns: 12 },
            sample(0, Phase::Down, 12, 3.0, true),
            sample(0, Phase::Move, 14, 4.0, false),
            sample(0, Phase::Up, 15, 5.0, false),
        ]
    );
    Ok(())
}

#[test]
fn fresh_action_down_cancels_stale_pointers_and_admits_the_new_gesture() {
    fresh_touch(0).unwrap();
}

#[test]
fn seeded_secondary_down_instead_of_fresh_down_keeps_the_stale_contact() {
    assert_eq!(fresh_touch(5), Err("stale pointer blocked the new gesture"));
}

#[test]
fn motion_uses_the_action_index_and_visits_each_moving_pointer() {
    let pointers = [(17, 12.5, 43.25), (29, 1.5, 2.5)];
    let mut records = Vec::new();
    let mut post = |motion| {
        collect_motion(motion, &mut records);
        true
    };
    let mut send = |kind, index, flags, at| {
        motion(
            MotionAction::new(kind, index, flags),
            at,
            pointers.into_iter(),
            &mut post,
        )
    };
    assert!(send(5, 1, 0, 8));
    assert!(send(2, 0, 0, 9));
    assert!(send(6, 1, 0, 10));
    assert!(send(3, 0, 0, 11));
    assert!(!send(4, 0, 0, 12));
    assert!(send(6, 1, 0x20, 13));
    assert_eq!(
        records,
        [
            Input::Pointer(PointerSample {
                id: 29,
                phase: Phase::Down,
                at_ns: 8,
                x_px: 1.5,
                y_px: 2.5,
                density: 1.0,
                primary: false,
            }),
            Input::Pointer(PointerSample {
                id: 17,
                phase: Phase::Move,
                at_ns: 9,
                x_px: 12.5,
                y_px: 43.25,
                density: 1.0,
                primary: false,
            }),
            Input::Pointer(PointerSample {
                id: 29,
                phase: Phase::Move,
                at_ns: 9,
                x_px: 1.5,
                y_px: 2.5,
                density: 1.0,
                primary: false,
            }),
            Input::Pointer(PointerSample {
                id: 29,
                phase: Phase::Up,
                at_ns: 10,
                x_px: 1.5,
                y_px: 2.5,
                density: 1.0,
                primary: false,
            }),
            Input::Pointer(PointerSample {
                id: 17,
                phase: Phase::Cancel,
                at_ns: 11,
                x_px: 12.5,
                y_px: 43.25,
                density: 1.0,
                primary: false,
            }),
            Input::Pointer(PointerSample {
                id: 29,
                phase: Phase::Cancel,
                at_ns: 11,
                x_px: 1.5,
                y_px: 2.5,
                density: 1.0,
                primary: false,
            }),
            Input::Cancel { at_ns: 11 },
            Input::Pointer(PointerSample {
                id: 29,
                phase: Phase::Cancel,
                at_ns: 13,
                x_px: 1.5,
                y_px: 2.5,
                density: 1.0,
                primary: false,
            }),
        ]
    );
}

#[test]
fn seeded_swapped_start_stop_fails_by_native_name() {
    let reason = stamp_case("nativeStart", MainHandle::lifecycle, Lifecycle::Stop).unwrap_err();
    println!("{reason}");
    assert_eq!(
        reason,
        "nativeStart delivered [StampedLifecycle { edge: Stop, at_ns: 800, input_ns: 8 }]"
    );
}

#[test]
fn launch_refusal_after_spawning_closes_the_frame_before_reporting_failure() {
    let (main, mut frame) = ShellCrossing::<u32>::new().split();
    let (sent, received) = channel();
    let (ready, started) = channel();
    let (wake, posted) = channel();
    let report = Arc::new(move |status| sent.send(status).unwrap());
    thread::scope(|scope| {
        let surface = Surface::open(
            main,
            || STAMP,
            report,
            |_| {
                scope.spawn(move || {
                    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));
                    ready.send(()).unwrap();
                    posted.recv_timeout(crate::WINDOW_WAIT_BOUND).unwrap();
                    assert_eq!(
                        frame.drain().lifecycle,
                        [StampedLifecycle {
                            edge: Lifecycle::Destroy,
                            at_ns: STAMP.0,
                            input_ns: STAMP.1,
                        }],
                    );
                });
                started.recv_timeout(crate::WINDOW_WAIT_BOUND).unwrap();
                Err("Choose a supported game.".into())
            },
        );
        assert!(surface.is_none());
        assert_eq!(
            received.try_recv().unwrap(),
            Err("Choose a supported game.".into())
        );
        assert!(received.try_recv().is_err());
    });
}

#[test]
fn frame_thread_reports_ready_and_failure_to_its_own_activity() {
    let (main, frame) = ShellCrossing::<u32>::new().split();
    let (sent, received) = channel();
    let report = Arc::new(move |event| sent.send(event).unwrap());
    let (go, wait) = channel();
    thread::scope(|scope| {
        let surface = Surface::open(
            main,
            || STAMP,
            report,
            |report| {
                scope.spawn(move || {
                    let mut frame = frame;
                    wait.recv().unwrap();
                    assert_eq!(frame.drain().window.unwrap().owner(), &17);
                    report(Ok(()));
                    report(Err("Restore the Android display surface.".into()));
                });
                Ok(())
            },
        );
        let mut surface = surface.unwrap();
        let id = window(&mut surface);
        assert!(received.try_recv().is_err());
        go.send(()).unwrap();
        assert_eq!(received.recv().unwrap(), Ok(()));
        assert_eq!(
            received.recv().unwrap(),
            Err("Restore the Android display surface.".into())
        );
        assert_eq!(
            surface.main.surface_destroyed(&id, STAMP.0),
            WaitOutcome::Completed
        );
    });
    assert!(received.try_recv().is_err());
}

fn full_queue_fresh_down(skip_cancel: bool) -> Result<(), &'static str> {
    let (surface, mut frame) = focused();
    let post = |kind, at_ns, id| {
        motion(
            MotionAction::new(kind, 0, 0),
            at_ns,
            [(id, at_ns as f32, 5.0)].into_iter(),
            |motion| {
                if let MotionInput::Sample(Input::Pointer(sample), true) = motion {
                    if skip_cancel && at_ns == 73 {
                        let secondary = PointerSample {
                            primary: false,
                            ..sample
                        };
                        return surface.main.input(Input::Pointer(secondary));
                    }
                }
                surface.main.post_motion(motion)
            },
        )
    };
    let pointer = |id, phase, at_ns| PointerSample {
        id,
        phase,
        at_ns,
        x_px: at_ns as f32,
        y_px: 5.0,
        density: 1.0,
        primary: false,
    };
    let mut expected = VecDeque::from([Input::Pointer(PointerSample {
        primary: true,
        ..pointer(0, Phase::Down, 10)
    })]);
    assert!(post(0, 10, 0));
    // Interleaving another contact's edges flushes each admitted move.
    for at in (11..71).step_by(3) {
        assert!(post(2, at, 0));
        assert!(post(5, at + 1, 1));
        assert!(post(6, at + 2, 1));
        expected.extend(
            [
                pointer(0, Phase::Move, at),
                pointer(1, Phase::Down, at + 1),
                pointer(1, Phase::Up, at + 2),
            ]
            .map(Input::Pointer),
        );
    }
    assert!(post(5, 71, 1));
    assert!(post(6, 72, 1));
    expected.extend([pointer(1, Phase::Down, 71), pointer(1, Phase::Up, 72)].map(Input::Pointer));
    assert_eq!(expected.len() + 1, INPUT_CAPACITY);

    assert!(!post(0, 73, 2));
    expected.push_back(Input::Cancel { at_ns: 73 });
    if frame.drain().inputs != expected {
        return Err("the refused down did not release the previous gesture");
    }
    assert!(!post(1, 75, 2), "the refused down admitted a hold");
    assert!(frame.drain().inputs.is_empty());
    Ok(())
}

#[test]
fn a_refused_fresh_down_cancels_the_held_pointer_and_preserves_queued_inputs() {
    full_queue_fresh_down(false).unwrap();
}

#[test]
fn seeded_refusing_the_fresh_down_without_cancel_leaves_the_previous_gesture_held() {
    assert_eq!(
        full_queue_fresh_down(true),
        Err("the refused down did not release the previous gesture")
    );
}
