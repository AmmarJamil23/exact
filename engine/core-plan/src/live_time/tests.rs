use super::*;

#[test]
fn english_time_wraps_tiny_negative_wall_to_midnight_not_noon() {
    let req = TimeRequest {
        datetime: 0.0,
        now: 0.0,
        format: "time-short",
        utc_offset: -1e-15,
    };
    assert_eq!(english(&req).as_deref(), Some("12:00 AM"));
    let med = TimeRequest {
        format: "time-medium",
        ..req
    };
    assert_eq!(english(&med).as_deref(), Some("12:00:00 AM"));
}

#[test]
fn idle_turns_share_both_maps_and_removal_only_copies_the_affected_map() {
    let mut core = exact_core::CoreSession::new(1);
    let (clock, bar) = core
        .turn(|t| Ok((t.create_text("")?, t.create_text("")?)))
        .unwrap();
    let mut live = LiveTimes::new(&crate::COLUMNS, None);
    Rc::make_mut(&mut live.nodes).insert(
        clock,
        LiveNode {
            is_time: true,
            due: Some(1000.),
            ..Default::default()
        },
    );
    Rc::make_mut(&mut live.intervals).insert(
        bar,
        Interval {
            due: Some(1500.),
            ..Default::default()
        },
    );
    live.next_due = Some(1000.);
    let mut names = exact_core::scene_names::Names::default();
    let (idle, changed) = core
        .turn(|t| live.stage(t, &mut names, 10., &live.context))
        .unwrap();
    assert!(!changed);
    assert!(Rc::ptr_eq(&idle.context, &live.context));
    assert!(Rc::ptr_eq(&idle.nodes, &live.nodes));
    assert!(Rc::ptr_eq(&idle.intervals, &live.intervals));
    let (next, _) = core
        .turn(|t| {
            t.remove(clock)?;
            idle.stage(t, &mut names, 20., &idle.context)
        })
        .unwrap();
    assert!(next.nodes.is_empty());
    assert!(live.nodes.contains_key(&clock));
    assert!(Rc::ptr_eq(&next.intervals, &live.intervals));
    assert_eq!(live.due(), Some(1000.));
    assert_eq!(next.due(), Some(1500.));
}

#[test]
fn static_relative_reservation_matches_reference_samples() {
    let mut values = vec!["in 59 min, 59 sec".into(), "59 min, 59 sec ago".into()];
    for minutes in [
        59.0,
        23.0 * 60.0,
        29.0 * 1440.0,
        11.0 * 43_200.0,
        9998.0 * 525_600.0,
    ] {
        for sign in [-1.0, 1.0] {
            let q = TimeRequest {
                datetime: 0.0,
                now: sign * minutes * 60_000.0,
                format: "relative",
                utc_offset: 0.0,
            };
            if let Some(v) = english(&q) {
                values.push(v);
            }
        }
    }
    assert_eq!(RELATIVE_RESERVATION, values.join("\n"));
}

#[test]
fn changing_the_clock_origin_replaces_the_display_and_deadline_together() {
    let plan = contract::compile(
        r#"component App:
  view:
    time datetime=-119000 format="relative" testId="age"
"#,
    )
    .unwrap();
    let mut session = crate::boot(&plan, 1, crate::Constraints::new(320 * 64, 240 * 64)).unwrap();
    let age = session.target("age").unwrap();
    assert_eq!(session.reader().get(age).unwrap().text, "1 min. ago");
    assert_eq!(session.due().unwrap().0, 1000.);
    let context = TimeContext {
        epoch_at_zero: 2000.,
        ..Default::default()
    };
    assert!(session.set_time_context(context.clone()).unwrap());
    assert_eq!(session.reader().get(age).unwrap().text, "2 min. ago");
    assert_eq!(session.due().unwrap().0, 59000.);
    assert!(!session.set_time_context(context).unwrap());
}
