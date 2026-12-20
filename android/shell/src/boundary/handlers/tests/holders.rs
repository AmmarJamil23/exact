use super::*;

fn suspended_extent(
    attached: bool,
    resize: impl FnOnce(&mut Surface<u32>) -> Result<(), ExtentRefusal>,
) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    let id = window(&mut surface);
    let owner = attached.then(|| frame.drain().window.unwrap());
    let refusal = resize(&mut surface);
    let batch = frame.drain();
    if batch.window.is_some() || batch.facts.is_some() {
        return Err("unsupported resize published stale facts");
    }
    assert_eq!(refusal, Err(ExtentRefusal::UnsupportedExtent));

    surface
        .insets([[2, 4, 6, 8], [0; 4], [0; 4], [0; 4]], 3.0, STAMP.0)
        .unwrap();
    let suppressed = frame.drain();
    assert!(suppressed.window.is_none() && suppressed.facts.is_none());
    surface.changed(HOLDER, 120, 200, 3.0, STAMP.0).unwrap();
    let batch = frame.drain();
    assert_eq!(batch.window.is_none(), attached);
    let owner = owner.or(batch.window).unwrap();
    assert_eq!(owner.id(), id);
    assert!(!owner.end_requested());
    assert_eq!(
        batch.facts,
        Some((
            id,
            RawViewFacts {
                width_px: 120,
                density: 3.0,
                status: Insets([2, 4, 6, 8]),
                ..expected_facts()
            }
        ))
    );
    Ok(())
}

#[test]
fn an_unsupported_active_extent_suspends_facts_until_a_supported_extent() {
    for attached in [true, false] {
        suspended_extent(attached, |surface| {
            surface.changed(HOLDER, 8193, 200, 3.0, STAMP.0)
        })
        .unwrap();
    }
}

#[test]
fn seeded_unsupported_resize_reusing_the_previous_extent_publishes_stale_facts() {
    let reason = suspended_extent(true, |surface| {
        surface.changed(HOLDER, 100, 200, 3.0, STAMP.0)
    })
    .unwrap_err();
    assert_eq!(reason, "unsupported resize published stale facts");
}

fn initial_projection(
    changed: impl FnOnce(&mut Surface<u32>) -> Result<(), ExtentRefusal>,
) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    surface.created(HOLDER, Some(17), STAMP);
    if changed(&mut surface) != Err(ExtentRefusal::Projection) {
        return Err("invalid initial density did not return a view refusal");
    }
    let refused = frame.drain();
    assert!(refused.window.is_none() && refused.facts.is_none());
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    let recovered = frame.drain();
    let owner = recovered.window.unwrap();
    assert_eq!(*owner.owner(), 17);
    assert_eq!(recovered.facts, Some((owner.id(), expected_facts())));
    Ok(())
}

#[test]
fn invalid_initial_density_refuses_but_retains_the_extent_for_correction() {
    initial_projection(|surface| surface.changed(HOLDER, 100, 200, 0.0, STAMP.0)).unwrap();
}

#[test]
fn seeded_silencing_an_invalid_initial_density_is_refused() {
    let reason = initial_projection(|surface| {
        assert_eq!(
            surface.changed(HOLDER, 100, 200, 0.0, STAMP.0),
            Err(ExtentRefusal::Projection)
        );
        Ok(())
    })
    .unwrap_err();
    assert_eq!(
        reason,
        "invalid initial density did not return a view refusal"
    );
}

fn overlapping_holders(end_replacement: bool) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    let a = window(&mut surface);
    let first = frame.drain().window.unwrap();
    assert_eq!(first.id(), a);
    surface.created(2, Some(18), (900, 9));
    let b = surface.holders[&2].id.clone();
    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));
    thread::scope(|scope| {
        let ending = scope.spawn(|| surface.destroyed(HOLDER, 1000));
        signalled
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(first.end_requested_at_ns(), Some(1000));
        drop(first);
        assert_eq!(ending.join().unwrap(), Some(WaitOutcome::Completed));
    });
    if end_replacement {
        assert_eq!(
            reap_pending(&mut frame, || surface.destroyed(2, 1000)),
            Some(WaitOutcome::Completed)
        );
    }
    surface.changed(HOLDER, 10, 20, 2.0, STAMP.0).unwrap();
    assert!(frame.drain().window.is_none());
    surface.changed(2, 120, 240, 2.0, STAMP.0).unwrap();
    let batch = frame.drain();
    let replacement = batch
        .window
        .ok_or("destroying A ended B before its first size")?;
    assert_eq!((*replacement.owner(), replacement.id()), (18, b.clone()));
    assert_eq!(
        batch.facts,
        Some((
            b,
            RawViewFacts {
                width_px: 120,
                height_px: 240,
                ..expected_facts()
            }
        ))
    );
    Ok(())
}

#[test]
fn destroying_an_active_holder_leaves_its_staged_replacement_live() {
    overlapping_holders(false).unwrap();
}

#[test]
fn seeded_ending_both_holders_discards_the_replacement() {
    assert_eq!(
        overlapping_holders(true),
        Err("destroying A ended B before its first size")
    );
}

fn superseded_projection(attached: bool, restore_stale: bool) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.created(HOLDER, Some(17), STAMP);
    let attached_owner = attached.then(|| {
        surface.changed(HOLDER, 80, 160, 2.0, STAMP.0).unwrap();
        frame.drain().window.unwrap()
    });
    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let stale = surface.reported;
    assert_eq!(
        surface.changed(HOLDER, 120, 240, 0.0, STAMP.0),
        Err(ExtentRefusal::Projection)
    );
    assert_eq!(surface.reported, stale);
    if restore_stale {
        let id = &surface.holders[&HOLDER].id;
        assert!(surface.main.update_facts(id, stale));
    }
    let refused = frame.drain();
    if refused.facts.is_some() || refused.window.is_some() {
        return Err("the superseded extent reached the stalled frame");
    }
    surface.insets([[0; 4]; 4], 3.0, STAMP.0).unwrap();
    let corrected = frame.drain();
    assert_eq!(corrected.window.is_some(), !attached);
    let owner = attached_owner.or(corrected.window).unwrap();
    let (id, facts) = corrected.facts.unwrap();
    assert_eq!((*owner.owner(), id), (17, owner.id()));
    assert_eq!(facts.derive().unwrap().pixels, [120, 240]);
    assert_eq!(facts.density, 3.0);
    Ok(())
}

#[test]
fn refused_projection_suspends_a_superseded_pending_extent() {
    for attached in [false, true] {
        superseded_projection(attached, false).unwrap();
    }
}

#[test]
fn seeded_queued_extent_survives_a_superseding_projection_refusal() {
    for attached in [false, true] {
        assert_eq!(
            superseded_projection(attached, true),
            Err("the superseded extent reached the stalled frame")
        );
    }
}

fn overlap_insets(destroy_staged: bool, route_to_staged: bool) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mount(ShellCrossing::with_bound(std::time::Duration::ZERO));
    let id = window(&mut surface);
    let owner = frame.drain().window.unwrap();
    surface.created(2, Some(23), (100, 10));
    let sides = [[0, 12, 0, 0], [0, 0, 0, 24], [0; 4], [6, 0, 0, 0]];
    let live = surface.window;
    if route_to_staged {
        surface.window = None;
    }
    surface.insets(sides, 3.0, 150).unwrap();
    surface.window = live;
    if destroy_staged {
        assert_eq!(surface.destroyed(2, 200), Some(WaitOutcome::TimedOut));
    }
    let batch = frame.drain();
    assert!(batch.window.is_none());
    let Some((updated, facts)) = batch.facts else {
        return Err("the live holder missed the Activity insets");
    };
    assert_eq!(updated, id);
    assert_eq!(facts.density, 3.0);
    assert_eq!(facts.derive().unwrap().safe_area, [2.0, 4.0, 0.0, 8.0]);
    assert!(!owner.end_requested());
    if destroy_staged {
        assert_eq!(surface.reported, facts);
    } else {
        surface.changed(2, 120, 240, 3.0, 200).unwrap();
        let batch = frame.drain();
        let replacement = batch.window.unwrap();
        assert_eq!(
            batch.facts,
            Some((
                replacement.id(),
                RawViewFacts {
                    width_px: 120,
                    height_px: 240,
                    ..facts
                }
            ))
        );
    }
    Ok(())
}

#[test]
fn activity_insets_reach_the_live_holder_during_overlap() {
    for destroy_staged in [true, false] {
        overlap_insets(destroy_staged, false).unwrap();
    }
}

#[test]
fn seeded_routing_activity_insets_to_an_unsized_holder_misses_the_live_holder() {
    assert_eq!(
        overlap_insets(true, true),
        Err("the live holder missed the Activity insets")
    );
}

fn supersession_stamp(at_ns: u64) -> Result<(), Option<u64>> {
    let (mut surface, mut frame) = focused();
    window(&mut surface);
    let first = frame.drain().window.unwrap();
    surface.created(2, Some(23), (100, 10));
    assert!(!first.end_requested());
    surface.changed(2, 120, 240, 2.0, at_ns).unwrap();
    let second = frame.drain().window.unwrap();
    assert_eq!(second.opened_at_ns(), 100);
    let end = first.end_requested_at_ns();
    drop(first);
    assert!(surface.main.input(Input::Pointer(motion_sample())));
    frame.drain();
    assert_eq!(surface.destroyed(HOLDER, 900), Some(WaitOutcome::Completed));
    assert!(frame.drain().inputs.is_empty());
    if end == Some(200) {
        Ok(())
    } else {
        Err(end)
    }
}

#[test]
fn the_callback_that_supersedes_a_live_window_stamps_its_end() {
    supersession_stamp(200).unwrap();
}

#[test]
fn seeded_using_the_creation_stamp_ends_the_live_holder_too_early() {
    assert_eq!(supersession_stamp(100), Err(Some(100)));
}

#[test]
fn refused_inset_publication_preserves_the_activity_report() {
    let (mut surface, mut frame) = mounted();
    window(&mut surface);
    let owner = frame.drain().window.unwrap();
    let previous = surface.reported;
    assert!(surface.main.lifecycle(Lifecycle::Destroy, 200, 20));
    surface
        .insets([[1, 2, 3, 4], [0; 4], [0; 4], [0; 4]], 4.0, 201)
        .unwrap();
    assert_eq!(surface.reported, previous);
    assert_eq!(owner.end_requested_at_ns(), Some(200));
    let batch = frame.drain();
    assert!(batch.window.is_none() && batch.facts.is_none());
}

fn corrected_replacement_extent(prefer_live: bool) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    window(&mut surface);
    let old = frame.drain().window.unwrap();
    surface.created(2, Some(23), (900, 90));
    assert_eq!(
        surface.changed(2, 120, 240, 0.0, 910),
        Err(ExtentRefusal::Projection)
    );
    assert!(frame.drain().window.is_none());
    let staged = surface.created;
    if prefer_live {
        surface.created = None;
    }
    surface.insets([[3, 6, 9, 12]; 4], 3.0, 920).unwrap();
    if prefer_live {
        surface.created = staged;
    }
    drop(old);
    assert_eq!(surface.destroyed(HOLDER, 930), Some(WaitOutcome::Completed));
    let batch = frame.drain();
    let replacement = batch
        .window
        .ok_or("corrected density left the replacement staged")?;
    assert_eq!(*replacement.owner(), 23);
    let (id, facts) = batch.facts.unwrap();
    assert_eq!(id, replacement.id());
    assert_eq!(
        (facts.width_px, facts.height_px, facts.density),
        (120, 240, 3.0)
    );
    assert_eq!(facts.status, Insets([3, 6, 9, 12]));
    Ok(())
}

#[test]
fn correcting_density_publishes_the_replacement_extent_without_another_size_callback() {
    corrected_replacement_extent(false).unwrap();
}

#[test]
fn seeded_corrected_density_sent_only_to_the_live_holder_strands_the_replacement() {
    assert_eq!(
        corrected_replacement_extent(true),
        Err("corrected density left the replacement staged")
    );
}

fn fifth_holder_failure(discard_refusal: bool) -> Result<(), usize> {
    struct Owner(i64, std::sync::mpsc::Sender<i64>);
    impl Drop for Owner {
        fn drop(&mut self) {
            self.1.send(self.0).unwrap();
        }
    }
    let (main, mut frame) = ShellCrossing::new().split();
    let (report, reports) = channel();
    let mut surface = Surface::open(
        main,
        || STAMP,
        Arc::new(move |result| report.send(result).unwrap()),
        |_| Ok(()),
    )
    .unwrap();
    let (release, released) = channel();
    for token in 1..=6 {
        let owner = Owner(token, release.clone());
        let stamps = (800 + token as u64, token as u64);
        if discard_refusal && token == 5 {
            assert_eq!(
                surface.main.stage_window(owner, stamps.0, stamps.1),
                Err(WindowRefusal::Capacity)
            );
        } else {
            surface.created(token, Some(owner), stamps);
        }
    }
    assert_eq!(released.try_iter().collect::<Vec<_>>(), [5, 6]);
    assert_eq!(
        surface.holders.keys().copied().collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    let results = reports.try_iter().collect::<Vec<_>>();
    assert!(results.iter().all(Result::is_err));
    let batch = frame.drain();
    assert!(batch.window.is_none());
    assert_eq!(
        batch.lifecycle,
        [StampedLifecycle {
            edge: Lifecycle::Destroy,
            at_ns: 805,
            input_ns: 5,
        }]
    );
    assert_eq!(released.try_iter().collect::<Vec<_>>(), [1, 2, 3, 4]);
    (results.len() == 1).then_some(()).ok_or(results.len())
}

#[test]
fn fifth_holder_reports_failure_once_and_leaves_the_four_owners_pinned() {
    fifth_holder_failure(false).unwrap();
}

#[test]
fn seeded_discarding_capacity_refusal_leaves_the_activity_without_a_failure_report() {
    assert_eq!(fifth_holder_failure(true), Err(0));
}

fn duplicate_density_reports(extra_exchange: impl Fn(&MainHandle<u32>)) -> Result<(), [usize; 2]> {
    let (mut surface, mut frame) = mounted();
    let sides = [[0; 4]; 4];
    surface.insets(sides, 2.0, 10).unwrap();
    let before = surface.main.snapshot_exchanges();
    surface.insets(sides, 2.0, 20).unwrap();
    extra_exchange(&surface.main);
    let before_first = surface.main.snapshot_exchanges() - before;
    window(&mut surface);
    drop(frame.drain().window.unwrap());
    assert_eq!(surface.destroyed(HOLDER, 900), Some(WaitOutcome::Completed));
    let before = surface.main.snapshot_exchanges();
    surface.insets(sides, 2.0, 30).unwrap();
    extra_exchange(&surface.main);
    let after_last = surface.main.snapshot_exchanges() - before;
    let exchanges = [before_first, after_last];
    (exchanges == [0, 0]).then_some(()).ok_or(exchanges)
}

#[test]
fn duplicate_density_reports_during_holder_gaps_exchange_no_snapshot() {
    duplicate_density_reports(|_| {}).unwrap();
}

#[test]
fn seeded_unchanged_density_exchanges_a_snapshot_in_each_holder_gap() {
    assert_eq!(
        duplicate_density_reports(crate::crossing::tests::exchange_unchanged),
        Err([1, 1])
    );
}

fn first_cutout(resize: impl FnOnce(&mut Surface<u32>)) -> Result<(), &'static str> {
    let (mut surface, mut frame) = mounted();
    surface.created(HOLDER, Some(17), STAMP);
    resize(&mut surface);
    let premature = frame.drain();
    if premature.window.is_some() || premature.facts.is_some() {
        return Err("size published a window before the first inset report");
    }
    let insets = [[0; 4], [0; 4], [0; 4], [12, 24, 0, 0]];
    surface.insets(insets, 2.0, STAMP.0).unwrap();
    let batch = frame.drain();
    let owner = batch.window.unwrap();
    assert_eq!(*owner.owner(), 17);
    assert_eq!(
        batch.facts,
        Some((
            owner.id(),
            RawViewFacts {
                cutout: Insets([12, 24, 0, 0]),
                ..expected_facts()
            }
        ))
    );
    assert!(frame.drain().facts.is_none());
    Ok(())
}

#[test]
fn first_size_waits_for_the_cutout_before_publishing_the_window() {
    first_cutout(|surface| surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap()).unwrap();
}

#[test]
fn seeded_fabricating_zero_insets_publishes_the_window_early() {
    let result = first_cutout(|surface| {
        surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
        surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    });
    assert_eq!(
        result,
        Err("size published a window before the first inset report")
    );
}

fn insets_after_frame_release(retain_insets: bool) -> RawViewFacts {
    let (mut surface, mut frame) = mounted();
    window(&mut surface);
    let owner = frame.drain().window.unwrap();
    thread::spawn(move || drop(owner)).join().unwrap();
    let previous = surface.reported;
    let status = [1, 2, 3, 4];
    surface
        .insets([status, [0; 4], [0; 4], [0; 4]], 3.0, 900)
        .unwrap();
    if !retain_insets {
        surface.reported = previous;
    }
    assert!(frame.drain().facts.is_none());
    assert_eq!(surface.destroyed(HOLDER, 901), Some(WaitOutcome::Completed));
    surface.created(2, Some(23), (902, 90));
    surface.changed(2, 240, 360, 3.0, 903).unwrap();
    let batch = frame.drain();
    let next = batch.window.unwrap();
    assert_eq!(*next.owner(), 23);
    let (id, facts) = batch.facts.unwrap();
    assert_eq!(id, next.id());
    facts
}

fn next_holder_insets(retain_insets: bool) -> Result<(), RawViewFacts> {
    let facts = insets_after_frame_release(retain_insets);
    (facts
        == RawViewFacts {
            width_px: 240,
            height_px: 360,
            status: Insets([1, 2, 3, 4]),
            density: 3.0,
            ..expected_facts()
        })
    .then_some(())
    .ok_or(facts)
}

#[test]
fn insets_after_frame_release_reach_the_next_holder_before_late_destruction() {
    next_holder_insets(true).unwrap();
}

#[test]
fn seeded_discarding_insets_after_frame_release_publishes_stale_rectangles() {
    assert_eq!(
        next_holder_insets(false),
        Err(RawViewFacts {
            width_px: 240,
            height_px: 360,
            density: 3.0,
            ..expected_facts()
        })
    );
}

#[test]
fn completed_small_holder_cannot_mask_replacement_inset_overflow() {
    let (mut surface, mut frame) = focused();
    surface.created(HOLDER, Some(17), STAMP);
    surface.insets([[0; 4]; 4], 2.0, 801).unwrap();
    surface.changed(HOLDER, 1, 1, 2.0, 802).unwrap();
    drop(frame.drain().window.unwrap());

    surface.created(2, Some(23), (803, 80));
    assert_eq!(
        surface.changed(2, 100, 200, 0.0, 804),
        Err(ExtentRefusal::Projection)
    );
    let previous = surface.reported;
    let tiny = f32::MIN_POSITIVE;
    assert!(RawViewFacts {
        density: tiny,
        ..previous
    }
    .derive()
    .is_some());
    assert_eq!(
        surface.insets([[0; 4]; 4], tiny, 805),
        Err(InsetRefusal::Projection)
    );
    assert_eq!(surface.reported, previous);
    assert!(motion(
        MotionAction::new(0, 0, 0),
        81,
        [(7, 100.0, 60.0)].into_iter(),
        |motion| surface.main.post_motion(motion)
    ));
    let refused = frame.drain();
    assert!(refused.window.is_none() && refused.facts.is_none());
    let Input::Pointer(sample) = refused.inputs[0] else {
        panic!("expected a touch using the last accepted density");
    };
    assert_eq!((refused.inputs.len(), sample.points()), (1, [50.0, 30.0]));

    surface.insets([[0; 4]; 4], 3.0, 806).unwrap();
    let recovered = frame.drain();
    let owner = recovered.window.unwrap();
    assert_eq!(*owner.owner(), 23);
    assert_eq!(
        recovered.facts,
        Some((
            owner.id(),
            RawViewFacts {
                density: 3.0,
                ..expected_facts()
            }
        ))
    );
    assert_eq!(surface.destroyed(HOLDER, 807), Some(WaitOutcome::Completed));
}

fn invalid_extent_exchanges(repeats: usize, repeat: impl Fn(&MainHandle<u32>)) -> [usize; 2] {
    let (mut surface, mut frame) = mounted();
    let started = std::time::Instant::now();
    surface.created(HOLDER, Some(17), STAMP);
    let before = surface.main.snapshot_exchanges();
    for _ in 0..repeats {
        assert_eq!(
            surface.changed(HOLDER, 0, 200, 2.0, STAMP.0),
            Err(ExtentRefusal::UnsupportedExtent)
        );
        repeat(&surface.main);
    }
    let staged = surface.main.snapshot_exchanges() - before;
    surface.insets([[0; 4]; 4], 2.0, STAMP.0).unwrap();
    surface.changed(HOLDER, 100, 200, 2.0, STAMP.0).unwrap();
    let before = surface.main.snapshot_exchanges();
    for _ in 0..repeats {
        assert_eq!(
            surface.changed(HOLDER, 0, 200, 2.0, STAMP.0),
            Err(ExtentRefusal::UnsupportedExtent)
        );
        repeat(&surface.main);
    }
    let published = surface.main.snapshot_exchanges() - before;
    let batch = frame.drain();
    assert!(batch.window.is_none() && batch.facts.is_none());
    println!("{repeats} invalid extent reports per holder: {staged} staged and {published} published exchanges in {:?}", started.elapsed());
    [staged, published]
}

#[test]
fn repeated_invalid_extents_exchange_only_when_published_facts_are_cleared() {
    for repeats in [1, 8] {
        assert_eq!(invalid_extent_exchanges(repeats, |_| {}), [0, 1]);
    }
}

#[test]
fn seeded_exchanging_after_every_invalid_extent_exceeds_the_bound() {
    for repeats in [1, 8] {
        assert_eq!(
            invalid_extent_exchanges(repeats, crate::crossing::tests::exchange_unchanged),
            [repeats, repeats + 1]
        );
    }
}

#[test]
fn holder_destroyed_before_size_waits_for_release_on_the_frame_thread() {
    struct Owner(std::sync::mpsc::Sender<thread::ThreadId>);
    impl Drop for Owner {
        fn drop(&mut self) {
            self.0.send(thread::current().id()).unwrap();
        }
    }
    let (mut surface, mut frame) = mount(ShellCrossing::new());
    let (release, released) = channel();
    surface.created(HOLDER, Some(Owner(release)), STAMP);
    assert!(frame.drain().window.is_none());
    assert!(released.try_recv().is_err());
    let (armed, ready) = channel();
    let (wake, wait) = std::sync::mpsc::sync_channel(1);
    let frame = thread::spawn(move || {
        frame.register_wake(Arc::new(move || {
            let _ = wake.try_send(());
        }));
        armed.send(()).unwrap();
        wait.recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let batch = frame.drain();
        assert!(batch.window.is_none() && batch.facts.is_none());
        thread::current().id()
    });
    ready
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    assert_eq!(surface.destroyed(HOLDER, 900), Some(WaitOutcome::Completed));
    let released_on = released.try_recv().unwrap();
    assert_eq!(released_on, frame.join().unwrap());
    assert_ne!(released_on, thread::current().id());
}
