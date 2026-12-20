//! W1 seeded tests for `LLP 1215.003` D2 (`GestureCommit` single-source projection).

use exact_motion::gesture::{
    GestureCommit, GestureCommitKind, GestureProgramEvent, GestureRuntime, PointerPhase,
    PointerSample, COMMIT_WIRE_DETENT_RELEASE, COMMIT_WIRE_HEIGHT_RELEASE, COMMIT_WIRE_SWIPE_LEFT,
    COMMIT_WIRE_SWIPE_RIGHT, COMMIT_WIRE_TRANSFORM_RELEASE,
};
use exact_motion::{Change, Engine, Property, Value};

fn seed_all(engine: &mut Engine, node: u64, height: Option<f64>) {
    seed_offset(engine, node, height, Value::ZERO);
}

fn seed_offset(engine: &mut Engine, node: u64, height: Option<f64>, offset: Value) {
    let slots = [
        (Property::Translate, offset),
        (Property::Scale, Value::scalar(1.)),
        (Property::Rotate, Value::ZERO),
        (Property::Opacity, Value::scalar(1.)),
    ];
    for (property, value) in slots
        .into_iter()
        .chain(height.map(|h| (Property::Height, Value::scalar(h))))
    {
        engine
            .observe(Change {
                node,
                property,
                value,
                velocity: None,
            })
            .unwrap();
    }
    engine.frame();
}

fn commits(evs: &[GestureProgramEvent]) -> Vec<GestureCommit> {
    evs.iter()
        .filter_map(|e| match e {
            GestureProgramEvent::Commit(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_drawer_release_uses_the_last_contact_position() {
    fn drag(moves: &[(f64, f64)], phase: PointerPhase) -> Vec<GestureCommit> {
        let mut engine = Engine::new();
        let mut runtime = GestureRuntime::new();
        seed_all(&mut engine, 3, Some(100.0));
        runtime
            .register_dsl(3, "height-drag(min=60, max=340, detents=100 280)")
            .unwrap();
        let sample = |phase, y, time| PointerSample::new(7, phase, 50.0, y, time);
        runtime
            .step_down(sample(PointerPhase::Down, 230.0, 0.0), &[3], &mut engine)
            .unwrap();
        for &(y, time) in moves {
            runtime
                .step(sample(PointerPhase::Move, y, time), &mut engine)
                .unwrap();
        }
        commits(
            &runtime
                .step(sample(phase, 55.0, 0.16), &mut engine)
                .unwrap(),
        )
    }

    let moves = [(220.0, 0.01), (220.0, 0.12), (55.0, 0.16)];
    let reference = drag(&moves, PointerPhase::Up);
    assert!(matches!(reference.as_slice(), [GestureCommit {
        node: 3, kind: GestureCommitKind::HeightRelease { height, velocity }
    }] if *height == 280.0 && *velocity > 0.0));
    assert_eq!(drag(&moves[..2], PointerPhase::Up), reference);
    assert!(drag(&[], PointerPhase::Up).is_empty());
    for phase in [PointerPhase::Cancel, PointerPhase::LostCapture] {
        assert!(drag(&moves[..2], phase).is_empty());
    }
}

#[test]
fn seeded_gesture_commit_projection_and_cancel_refusal() {
    // 1. Commit-less swipe(both, knee=64) with zero release velocity resolves exact direction from projection!
    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();
    seed_all(&mut engine, 1, None);
    rt.register_dsl(1, "swipe(both, knee=64)").unwrap();

    use PointerPhase::{Cancel, Down, Move, Up};
    let mut drag = |trace: &[_]| contact_trace(&mut rt, &mut engine, 1, trace).0;
    let cs = drag(&[
        (1, Down, 200., 50., 0.),
        (1, Move, 180., 50., 0.01),
        (1, Move, 110., 50., 0.04),
        (1, Up, 110., 50., 0.20),
    ]);
    assert_eq!(cs.len(), 1);
    assert_eq!(cs[0].node, 1);
    assert_eq!(cs[0].kind, GestureCommitKind::SwipeLeft);
    assert_eq!(cs[0].wire_id(), COMMIT_WIRE_SWIPE_LEFT);
    assert_eq!(cs[0].format_payload(), "");

    let sub = drag(&[
        (2, Down, 200., 50., 0.50),
        (2, Move, 210., 50., 0.51),
        (2, Move, 235., 50., 0.52),
        (2, Up, 235., 50., 0.54),
    ]);
    assert!(sub.is_empty(), "sub-knee swipe must never commit");

    let cancelled = drag(&[
        (3, Down, 200., 50., 1.00),
        (3, Move, 212., 50., 1.01),
        (3, Move, 320., 50., 1.03),
        (3, Cancel, 320., 50., 1.05),
    ]);
    assert!(cancelled.is_empty(), "Cancel must never emit GestureCommit");

    let cs_r = drag(&[
        (4, Down, 200., 50., 1.50),
        (4, Move, 212., 50., 1.51),
        (4, Move, 290., 50., 1.53),
        (4, Up, 290., 50., 1.55),
    ]);
    assert_eq!(cs_r.len(), 1);
    assert_eq!(cs_r[0].kind, GestureCommitKind::SwipeRight);
    assert_eq!(cs_r[0].wire_id(), COMMIT_WIRE_SWIPE_RIGHT);

    // 2. Detent sheet (translate) -> DetentRelease(target, velocity); LostCapture -> ZERO commits!
    seed_all(&mut engine, 2, None);
    rt.register_dsl(2, "detents(translate, -240, -120, 0, resistance=0.2)")
        .unwrap();
    rt.step_down(
        PointerSample::new(5, PointerPhase::Down, 100.0, 300.0, 2.00),
        &[2],
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(5, PointerPhase::Move, 100.0, 150.0, 2.04),
        &mut engine,
    )
    .unwrap();
    let lost = rt
        .step(
            PointerSample::new(5, PointerPhase::LostCapture, 100.0, 150.0, 2.05),
            &mut engine,
        )
        .unwrap();
    assert!(commits(&lost).is_empty(), "LostCapture must never commit");

    rt.step_down(
        PointerSample::new(6, PointerPhase::Down, 100.0, 300.0, 2.50),
        &[2],
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(6, PointerPhase::Move, 100.0, 280.0, 2.51),
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(6, PointerPhase::Move, 100.0, 150.0, 2.54),
        &mut engine,
    )
    .unwrap();
    let detent_end = rt
        .step(
            PointerSample::new(6, PointerPhase::Up, 100.0, 150.0, 2.56),
            &mut engine,
        )
        .unwrap();
    let dc = commits(&detent_end);
    assert_eq!(dc.len(), 1);
    assert_eq!(dc[0].wire_id(), COMMIT_WIRE_DETENT_RELEASE);
    match &dc[0].kind {
        GestureCommitKind::DetentRelease { target, velocity } => {
            assert!((*target - (-240.0)).abs() < 1e-6, "target={target}");
            assert!(velocity.is_finite());
        }
        other => panic!("expected DetentRelease, got {other:?}"),
    }

    // 3. Height detents -> HeightRelease(height, velocity) with wire ID 12.
    seed_all(&mut engine, 3, Some(100.0));
    rt.register_dsl(3, "detents(height, 100, 300, 500, resistance=0.2)")
        .unwrap();
    rt.step_down(
        PointerSample::new(7, PointerPhase::Down, 100.0, 100.0, 3.00),
        &[3],
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(7, PointerPhase::Move, 100.0, 120.0, 3.01),
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(7, PointerPhase::Move, 100.0, 320.0, 3.04),
        &mut engine,
    )
    .unwrap();
    let h_end = rt
        .step(
            PointerSample::new(7, PointerPhase::Up, 100.0, 320.0, 3.06),
            &mut engine,
        )
        .unwrap();
    let hc = commits(&h_end);
    assert_eq!(hc.len(), 1);
    assert_eq!(hc[0].wire_id(), COMMIT_WIRE_HEIGHT_RELEASE);
    assert!(matches!(
        hc[0].kind,
        GestureCommitKind::HeightRelease { height, velocity } if height >= 300.0 && velocity.is_finite()
    ));

    // 4. photo-transform coalesces Translate + Scale into ONE TransformRelease(x, y, scale, vx, vy, vscale)!
    seed_all(&mut engine, 4, None);
    rt.register_dsl(4, "photo-transform(min-scale=0.6, max-scale=3.0)")
        .unwrap();
    rt.step_down(
        PointerSample::new(10, PointerPhase::Down, -40.0, 0.0, 4.00),
        &[4],
        &mut engine,
    )
    .unwrap();
    rt.step_down(
        PointerSample::new(11, PointerPhase::Down, 40.0, 0.0, 4.005),
        &[4],
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(10, PointerPhase::Move, -70.0, 10.0, 4.03),
        &mut engine,
    )
    .unwrap();
    rt.step(
        PointerSample::new(11, PointerPhase::Move, 90.0, 10.0, 4.035),
        &mut engine,
    )
    .unwrap();
    let mut tc = Vec::new();
    tc.extend(commits(
        &rt.step(
            PointerSample::new(10, PointerPhase::Up, -70.0, 10.0, 4.05),
            &mut engine,
        )
        .unwrap(),
    ));
    tc.extend(commits(
        &rt.step(
            PointerSample::new(11, PointerPhase::Up, 90.0, 10.0, 4.06),
            &mut engine,
        )
        .unwrap(),
    ));
    assert_eq!(
        tc.len(),
        1,
        "photo-transform must coalesce Translate+Scale into exactly ONE commit"
    );
    assert_eq!(tc[0].wire_id(), COMMIT_WIRE_TRANSFORM_RELEASE);
    match &tc[0].kind {
        GestureCommitKind::TransformRelease {
            x,
            y,
            scale,
            vx,
            vy,
            vscale,
        } => {
            assert!(x.is_finite() && y.is_finite());
            assert!(*scale > 1.2 && *scale <= 3.0, "scale={scale}");
            assert!(vx.is_finite() && vy.is_finite() && vscale.is_finite());
            let parts: Vec<f64> = tc[0]
                .format_payload()
                .split(',')
                .map(|p| p.parse().unwrap())
                .collect();
            assert_eq!(parts, vec![*x, *y, *scale, *vx, *vy, *vscale]);
        }
        other => panic!("expected TransformRelease, got {other:?}"),
    }

    // 5. Seeded invalid domain check: scale <= 0 or NaN is refused by is_valid().
    let bad = GestureCommit {
        node: 4,
        kind: GestureCommitKind::TransformRelease {
            x: 0.0,
            y: 0.0,
            scale: 0.0,
            vx: 0.0,
            vy: 0.0,
            vscale: 0.0,
        },
    };
    assert!(!bad.is_valid(), "W1 seed: scale=0 must be refused");
}

#[test]
fn a_pan_moves_the_node_from_where_it_catches_it() {
    fn presented(events: &[GestureProgramEvent]) -> Option<Value> {
        events.iter().rev().find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(*value),
            _ => None,
        })
    }

    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();
    let authored = Value::four(40.0, -12.0, 10.0, -5.0);
    seed_offset(&mut engine, 8, None, authored);
    rt.register_dsl(8, "pan(any)").unwrap();

    let sample = |phase, x, y, time| PointerSample::new(1, phase, x, y, time);
    rt.step_down(
        sample(PointerPhase::Down, 10.0, 10.0, 0.0),
        &[8],
        &mut engine,
    )
    .unwrap();
    let began = rt
        .step(sample(PointerPhase::Move, 30.0, 10.0, 0.016), &mut engine)
        .unwrap();
    assert_eq!(presented(&began), Some(authored));
    let moved = rt
        .step(sample(PointerPhase::Move, 45.0, 15.0, 0.032), &mut engine)
        .unwrap();
    let held = Value::four(55.0, -7.0, 10.0, -5.0);
    assert_eq!(presented(&moved), Some(held));
    assert_eq!(engine.value(8, Property::Translate), Some(held));
    rt.step(sample(PointerPhase::Up, 45.0, 15.0, 0.048), &mut engine)
        .unwrap();

    // Catch the released node in flight.
    rt.step_down(
        sample(PointerPhase::Down, 100.0, 100.0, 0.08),
        &[8],
        &mut engine,
    )
    .unwrap();
    engine.advance(0.1).unwrap();
    let caught = engine.value(8, Property::Translate).unwrap();
    assert!(caught.x > 1.0, "already at rest: {caught:?}");
    let began = rt
        .step(sample(PointerPhase::Move, 120.0, 100.0, 0.1), &mut engine)
        .unwrap();
    assert_eq!(presented(&began), Some(caught));
}

#[test]
fn a_photo_pinch_keeps_the_remaining_finger_until_release() {
    use GestureCommitKind::TransformRelease;
    use PointerPhase::{Cancel, Down, Move, Up};

    for end in [Up, Cancel] {
        let mut engine = Engine::new();
        let mut rt = GestureRuntime::new();
        seed_all(&mut engine, 1, None);
        rt.register_dsl(1, "photo-transform(cx=200,cy=200)")
            .unwrap();
        let point = |id, phase, x, t| PointerSample::new(id, phase, x, 200., t);
        for (id, x) in [(1, 160.), (2, 240.)] {
            rt.step_down(point(id, Down, x, 0.), &[1], &mut engine)
                .unwrap();
        }
        // The pinch starts before the midpoint travels far enough for a pan.
        rt.step(point(1, Move, 156., 0.01), &mut engine).unwrap();
        rt.step(point(2, Move, 244., 0.02), &mut engine).unwrap();
        let scale = engine.value(1, Property::Scale).unwrap().x;
        let x = engine.value(1, Property::Translate).unwrap().x;
        let first = rt.step(point(1, Up, 156., 0.03), &mut engine).unwrap();
        assert!(commits(&first).is_empty(), "{first:?}");
        rt.step(point(2, Move, 264., 0.04), &mut engine).unwrap();
        let last = rt.step(point(2, end, 264., 0.05), &mut engine).unwrap();
        let releases = commits(&last);
        assert_eq!(releases.len(), usize::from(end == Up));
        for release in releases {
            let TransformRelease {
                x: tx, scale: s, ..
            } = release.kind
            else {
                panic!("{release:?}")
            };
            assert_eq!((tx, s), (x + 20., scale));
        }
        assert!(!engine.is_held(1, Property::Translate));
    }
}

#[test]
fn seeded_compound_recognizer_commits_doubletap_longpress_and_sequence_pan() {
    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();

    // 1. simultaneous(photo-transform, tap(taps=2)) -> DoubleTap on 2 taps, 0 on 1 tap.
    seed_all(&mut engine, 5, None);
    rt.register_dsl(
        5,
        "photo-transform(min-scale=0.6, max-scale=3.0); tap(taps=2); simultaneous(0, 1)",
    )
    .unwrap();
    rt.step_down(
        PointerSample::new(1, PointerPhase::Down, 50.0, 50.0, 1.00),
        &[5],
        &mut engine,
    )
    .unwrap();
    let one_tap = commits(
        &rt.step(
            PointerSample::new(1, PointerPhase::Up, 50.0, 50.0, 1.04),
            &mut engine,
        )
        .unwrap(),
    );
    assert!(one_tap.is_empty(), "single tap must not commit DoubleTap");
    rt.step_down(
        PointerSample::new(2, PointerPhase::Down, 51.0, 50.0, 1.12),
        &[5],
        &mut engine,
    )
    .unwrap();
    let two_tap = commits(
        &rt.step(
            PointerSample::new(2, PointerPhase::Up, 51.0, 50.0, 1.16),
            &mut engine,
        )
        .unwrap(),
    );
    assert_eq!(two_tap.len(), 1);
    assert_eq!(two_tap[0].kind, GestureCommitKind::DoubleTap);

    // 2. sequence(long-press(duration=0.35), pan) -> early release emits 0 commits;
    //    holding 0.36s emits LongPress + Medium haptic; dragging + Up emits PanRelease(vx, vy).
    seed_all(&mut engine, 6, None);
    rt.register_dsl(6, "long-press(duration=0.35); pan; sequence(0, 1)")
        .unwrap();
    rt.step_down(
        PointerSample::new(3, PointerPhase::Down, 20.0, 20.0, 2.00),
        &[6],
        &mut engine,
    )
    .unwrap();
    assert!(rt.next_deadline().is_some());
    let early = commits(
        &rt.step(
            PointerSample::new(3, PointerPhase::Up, 20.0, 20.0, 2.15),
            &mut engine,
        )
        .unwrap(),
    );
    assert!(early.is_empty(), "early release must not fire LongPress");

    rt.step_down(
        PointerSample::new(4, PointerPhase::Down, 20.0, 20.0, 3.00),
        &[6],
        &mut engine,
    )
    .unwrap();
    let hold_evs = rt.advance(3.36, &mut engine).unwrap();
    assert!(
        hold_evs
            .iter()
            .any(|e| matches!(e, GestureProgramEvent::Haptic(_))),
        "long-press must emit haptic cue"
    );
    let lp = commits(&hold_evs);
    assert_eq!(lp.len(), 1);
    assert_eq!(lp[0].kind, GestureCommitKind::LongPress);

    // Drag after long-press -> translates live, then Up emits PanRelease!
    let drag_evs = rt
        .step(
            PointerSample::new(4, PointerPhase::Move, 80.0, 110.0, 3.42),
            &mut engine,
        )
        .unwrap();
    assert!(
        drag_evs
            .iter()
            .any(|e| matches!(e, GestureProgramEvent::Present { .. })),
        "sequenced pan must stream live Present translation"
    );
    let rel = commits(
        &rt.step(
            PointerSample::new(4, PointerPhase::Up, 120.0, 140.0, 3.46),
            &mut engine,
        )
        .unwrap(),
    );
    assert_eq!(rel.len(), 1);
    // The contact's last 40 ms: (80, 110) to (120, 140).
    assert!(
        matches!(
            rel[0].kind,
            GestureCommitKind::PanRelease { vx, vy }
                if (vx - 1000.0).abs() < 1.0 && (vy - 750.0).abs() < 1.0
        ),
        "{:?}",
        rel[0].kind
    );
}

fn contact_trace(
    rt: &mut GestureRuntime,
    engine: &mut Engine,
    node: u64,
    trace: &[(u32, PointerPhase, f64, f64, f64)],
) -> (Vec<GestureCommit>, f64) {
    let mut releases = Vec::new();
    let mut peak = 1_f64;
    for &(id, phase, x, y, time) in trace {
        let sample = PointerSample::new(id, phase, x, y, time);
        let events = if phase == PointerPhase::Down {
            rt.step_down(sample, &[node], engine)
        } else {
            rt.step(sample, engine)
        }
        .unwrap();
        releases.extend(commits(&events));
        peak = peak.max(engine.value(node, Property::Scale).unwrap().x);
    }
    (releases, peak)
}

#[test]
fn a_motion_profile_cannot_make_negative_slop_valid() {
    use exact_motion::gesture::PlatformFeel;

    for dsl in [
        "pan(x,slop=-1); photo-transform(); simultaneous(0,1)",
        "pan(x,slop=-1)",
        "tap(slop=-1)",
    ] {
        let mut rt = GestureRuntime::new();
        assert!(rt.register_dsl(1, dsl).is_err(), "{dsl}");
        rt.set_platform_feel(PlatformFeel::ios());
        assert!(rt.register_dsl(1, dsl).is_err(), "{dsl}");
    }
}

#[test]
fn a_short_pan_cannot_arm_the_next_pinch() {
    use PointerPhase::{Down, Move, Up};

    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();
    for (node, dsl, expected) in [
        (1, "pan(x,slop=1)", 1),
        (2, "pan(x,slop=1); photo-transform(); simultaneous(0,1)", 0),
    ] {
        seed_all(&mut engine, node, None);
        rt.register_dsl(node, dsl).unwrap();
        let t = node as f64;
        let (releases, _) = contact_trace(
            &mut rt,
            &mut engine,
            node,
            &[
                (1, Down, 150., 50., t),
                (1, Move, 148., 50., t + 0.05),
                (1, Up, 148., 50., t + 0.10),
            ],
        );
        assert_eq!(releases.len(), expected);
    }
}

#[test]
fn photo_paging_reports_a_single_finger_before_the_transform() {
    check_page_pan("pan(x); photo-transform(cx=100,cy=50); simultaneous(0,1)");
    check_page_pan(
        "pan(x,pointers=1..2); photo-transform(cx=100,cy=50); pinch(min-delta=0);
             simultaneous(0,1); simultaneous(1,2); exclusive(2,0)",
    );
}

fn check_page_pan(dsl: &str) {
    use GestureCommitKind::{PanRelease, TransformRelease};
    use PointerPhase::{Cancel, Down, LostCapture, Move, Up};

    for end in [None, Some(Up), Some(Cancel), Some(LostCapture)] {
        let mut engine = Engine::new();
        let mut rt = GestureRuntime::new();
        seed_offset(&mut engine, 1, None, Value::new(-25., 12.));
        rt.register_dsl(1, dsl).unwrap();
        let mut time = 0.;
        let mut run = |trace: &[(u32, PointerPhase, f64)]| {
            let mut releases = Vec::new();
            let mut peak = 1_f64;
            for &(id, phase, x) in trace {
                time += 0.05;
                let sample = PointerSample::new(id, phase, x, 50., time);
                let events = if phase == Down {
                    rt.step_down(sample, &[1], &mut engine)
                } else {
                    rt.step(sample, &mut engine)
                }
                .unwrap();
                releases.extend(commits(&events).into_iter().map(|c| c.kind));
                peak = peak.max(engine.value(1, Property::Scale).unwrap().x);
            }
            (releases, peak)
        };
        let drag = [(1, Down, 150.), (1, Move, 144.), (1, Move, 48.)];
        run(&drag);
        let Some(end) = end else {
            let (releases, _) = run(&[(1, Up, 48.)]);
            let [PanRelease { .. }, TransformRelease { x, y, scale, .. }] = releases.as_slice()
            else {
                panic!("{releases:?}");
            };
            assert_eq!((*x, *y, *scale), (-121., 12., 1.));
            continue;
        };
        let (releases, peak) = run(&[
            (2, Down, 128.),
            (2, Move, 224.),
            (2, Move, 128.),
            (1, end, 48.),
        ]);
        assert!((peak - 2.2).abs() < 1e-6, "{peak}");
        assert!(!releases.iter().any(|c| matches!(c, PanRelease { .. })));
        // Neither replacement may start a fresh page turn while a finger remains.
        let (releases, _) = run(&[
            (3, Down, 224.),
            (3, Move, 120.),
            (2, Up, 128.),
            (4, Down, 224.),
            (4, Move, 210.),
            (4, Move, 120.),
            (4, Up, 120.),
            (3, Up, 120.),
        ]);
        assert!(
            !releases.iter().any(|c| matches!(c, PanRelease { .. })),
            "{releases:?}"
        );
        run(&drag);
        let (releases, _) = run(&[(1, Up, 48.)]);
        assert!(
            matches!(
                releases.as_slice(),
                [PanRelease { .. }, TransformRelease { .. }]
            ),
            "{releases:?}"
        );
    }
}

#[test]
fn photo_pinch_releases_its_first_sample_before_the_pan_threshold() {
    use PointerPhase::{Down, Move, Up};
    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();
    seed_all(&mut engine, 1, None);
    rt.register_dsl(1, "photo-transform(cx=200,cy=200)")
        .unwrap();
    let sample = |id, phase, x, t| PointerSample::new(id, phase, x, 200., t);
    for (id, x) in [(1, 160.), (2, 240.)] {
        rt.step_down(sample(id, Down, x, 0.), &[1], &mut engine)
            .unwrap();
    }
    rt.step(sample(1, Move, 156., 0.01), &mut engine).unwrap();
    let first = rt.step(sample(1, Up, 156., 0.02), &mut engine).unwrap();
    let last = rt.step(sample(2, Up, 240., 0.03), &mut engine).unwrap();
    let mut releases = commits(&first);
    releases.extend(commits(&last));
    assert_eq!(releases.len(), 1);
    let GestureCommitKind::TransformRelease { x, y, scale, .. } = releases[0].kind else {
        panic!("{releases:?}");
    };
    assert!(
        (scale - 1.05).abs() < 1e-6 && (x + 2.).abs() < 1e-6 && y == 0.,
        "{releases:?}"
    );
}
