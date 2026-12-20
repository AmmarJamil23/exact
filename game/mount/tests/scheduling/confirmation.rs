use super::*;
use exact_gpu_device::PresentTarget;

fn reply_to(d: Drawable, body: ReplyBody) -> Reply {
    Reply {
        submission: d.submission,
        generation: d.generation,
        body,
    }
}

fn lost(d: Drawable) -> Reply {
    reply_to(
        d,
        ReplyBody::DeviceLost {
            generation: d.generation,
        },
    )
}

#[test]
fn a_lost_surface_is_closed_when_its_holder_is_answered() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.replies(&[lost(h.drawable.unwrap())]);
    let end = h.handle.end_window(WindowId::INITIAL, WallTime(4)).unwrap();
    assert_eq!(
        end.wait(Duration::ZERO),
        WindowEnd::TimedOut { first: true }
    );
    h.handle.unmount(WallTime(5), false).unwrap();
    assert!(matches!(h.mount.turn(BOUND).unwrap(), Turn::Ended));
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    let t = h.trace.borrow();
    let completion = t.log.iter().position(|s| *s == "completion").unwrap();
    assert!(
        t.log[..completion].contains(&"native closed"),
        "{:?}",
        t.log
    );
    assert!(
        t.log[..completion].contains(&"device dropped"),
        "the failed generation's device must close before the window's end completes: {:?}",
        t.log
    );
}

// Open the world's own envelope at its save mark and run its first live tick.
fn reopen(bytes: &[u8], at: WallTime) -> interim::Interim {
    let mut world = interim::Interim::new("{}").unwrap();
    assert!(world.load(bytes, at));
    world.tape = Some(Vec::new());
    world
        .shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(()))
        .unwrap();
    world.view(facts()).unwrap();
    for t in [0, P] {
        world
            .frame(
                clock(t, t, P),
                &mut Frame {
                    commands: vec![],
                    bytes: vec![],
                },
            )
            .unwrap();
    }
    world
}

#[test]
fn the_stop_save_and_the_live_world_agree_on_the_absence() {
    let (mount, handle, trace) =
        script::open_fixture("{}", None, Format::Rgba8Unorm, true).unwrap();
    let mut h = Host::from_parts(mount, handle, trace.clone());
    h.handle.stop(WallTime(10)).unwrap();
    h.handle
        .end_window(WindowId::INITIAL, WallTime(20))
        .unwrap();
    h.handle
        .window(
            WindowId(2),
            script::Window::default(),
            facts(),
            WallTime(30),
        )
        .unwrap();
    h.handle.start(WallTime(40)).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    h.frame(clock(P, P, P)).unwrap();
    let t = trace.borrow();
    let saved = reopen(t.saved.as_ref().unwrap(), WallTime(10));
    let away = |w: &interim::Tick| w.away;
    assert_eq!(
        (
            t.tape.iter().find_map(away),
            saved.tape.unwrap().iter().find_map(away)
        ),
        (Some(30), Some(0))
    );
    assert_eq!(
        t.states,
        [
            (Event::Interrupt, WallTime(10)),
            (Event::Hide, WallTime(20)),
            (Event::Show, WallTime(30)),
            (Event::Restore, WallTime(40))
        ]
    );
}

fn focus_save(n: usize) {
    let mut h = Host::new();
    for _ in 0..n {
        h.post(1, "set 17").unwrap();
    }
    h.handle.focus(HostTime(2), WallTime(10), false).unwrap();
    h.mount.turn(BOUND).unwrap();
    let t = h.trace.borrow();
    let bytes = t.saved.as_ref().unwrap();
    let world = reopen(bytes, WallTime(10));
    assert!(!world.play.focused, "focus after reopening with {n} posts");
    let tape = world.tape.unwrap();
    let inputs = &tape[0].inputs;
    assert_eq!(inputs.len(), n + 1);
    assert_eq!(inputs.last(), Some(&Message::Focus(false)));
    assert!(inputs[..n]
        .iter()
        .all(|i| matches!(i, Message::Post(s) if s.as_ref() == "set 17")));
    assert_eq!(t.saves, [WallTime(10)]);
    let mut resumed = Host::mount("{}", Some(bytes), Format::Rgba8Unorm).unwrap();
    assert!(resumed.aside.is_none());
    resumed.trace.borrow_mut().log.clear();
    resumed.frame(clock(0, 0, P)).unwrap();
    resumed.frame(clock(P, P, P)).unwrap();
    let trace = resumed.trace.borrow();
    assert_eq!(trace.log.contains(&"fresh presses"), n + 1 >= MAX_INPUTS);
}

#[test]
fn focus_loss_is_in_the_envelope_that_it_requested() {
    focus_save(1);
}

#[test]
fn a_reserved_loss_is_durable_behind_every_ordinary_input() {
    focus_save(MAX_INPUTS - 1);
    focus_save(MAX_INPUTS);
}

#[test]
fn a_presentation_ready_during_detach_is_measured_before_loss() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.post(P, "set 1").unwrap();
    h.frame(clock(P, P, P)).unwrap();
    let d = h.drawable.unwrap();
    let device_lost = lost(d);
    let readback = reply_to(
        d,
        ReplyBody::Readback {
            id: 1,
            width: 1,
            height: 1,
            format: Format::Rgba8Unorm,
            bytes: vec![0, 0, 0, 255],
        },
    );
    {
        let mut t = h.trace.borrow_mut();
        t.lose_at_end = true;
        t.during_detach.extend([
            device_lost.clone(),
            reply_to(
                d,
                ReplyBody::Presentation(Presentation::Presented { at: 77 }),
            ),
            readback.clone(),
        ]);
    }
    h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
    h.mount.turn(BOUND).unwrap();
    let t = h.trace.borrow();
    assert!(t.readings.contains(&Reading::Input {
        stamp: HostTime(P),
        shown: HostTime(77)
    }));
    assert!(
        t.delivered.contains(&readback),
        "detach must deliver the ready readback alongside the picture receipt"
    );
    assert!(
        t.delivered.contains(&device_lost),
        "detach must deliver the polled device-loss reply before closing"
    );
    assert_eq!(t.events.iter().filter(|e| **e == Event::Lose).count(), 1);
}

#[test]
fn loss_measures_a_shown_picture_whose_commit_has_yet_to_arrive() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.post(P, "set 1").unwrap();
    h.trace.borrow_mut().hold_commits = true;
    h.frame(clock(P, P, P)).unwrap();
    let d = h.drawable.unwrap();
    h.presented(d, HostTime(81));
    assert!(h.measurements.is_empty());
    h.replies(&[lost(d)]);
    assert_eq!(h.measurements, [(HostTime(P), HostTime(81))]);
    assert_eq!(h.mount.counts().presented, 1);
}

#[test]
fn an_omitted_present_waits_for_commands_without_a_ticket() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.trace.borrow_mut().hold_commits = true;
    h.trace.borrow_mut().mismatch = true;
    assert!(h.frame(clock(0, 0, P)).unwrap().1.picture().is_none());
    assert!(h.trace.borrow().expiry_requests.is_empty());
    h.trace.borrow_mut().now = 3_000_000_000;
    assert!(matches!(
        h.mount.turn(BOUND).unwrap(),
        Turn::Wait(Next::Rest)
    ));
    h.replies(&[reply_to(h.drawable.unwrap(), ReplyBody::Committed)]);
    h.trace.borrow_mut().mismatch = false;
    assert!(h
        .frame(clock(3_000_000_000, 3_000_000_000, P))
        .unwrap()
        .1
        .picture()
        .is_some());
}

#[test]
fn the_world_receives_one_skip_and_redraws_the_owed_picture() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    let d = h.drawable.unwrap();
    let r = reply_to(d, ReplyBody::PresentSkipped { surface: SURFACE });
    h.replies(&[r.clone(), r]);
    let skips = h
        .trace
        .borrow()
        .delivered
        .iter()
        .filter(|r| {
            matches!(
                r.body,
                ReplyBody::PresentSkipped { .. }
                    | ReplyBody::Presentation(Presentation::PresentSkipped)
            )
        })
        .count();
    assert_eq!(skips, 1);
    assert!(h.frame(clock(P, P, P)).unwrap().1.picture().is_some());
}

row!(
    an_earlier_surface_skip_leaves_the_mounted_picture_pending,
    seeded_earlier_surface_skip_is_attributed_to_the_mounted_picture,
    "earlier skip must leave the mounted picture pending",
    |bad| {
        let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
        let (_, frame) = h.frame(clock(0, 0, P)).unwrap();
        assert!(matches!(
            frame.picture(),
            Some(PresentTarget::Surface {
                surface: SURFACE,
                ..
            })
        ));
        let d = h.drawable.unwrap();
        let earlier = SurfaceId(SURFACE.0 + 1);
        let skipped = reply_to(
            d,
            ReplyBody::PresentSkipped {
                surface: if bad { SURFACE } else { earlier },
            },
        );
        h.replies(std::slice::from_ref(&skipped));
        assert_eq!(
            h.mount.counts(),
            Outcomes::default(),
            "earlier skip must leave the mounted picture pending"
        );
        assert_eq!(h.trace.borrow().delivered.last(), Some(&skipped));
        let presented = reply_to(
            d,
            ReplyBody::Presentation(Presentation::Presented { at: 77 }),
        );
        h.replies(std::slice::from_ref(&presented));
        assert_eq!(
            h.mount.counts(),
            Outcomes {
                presented: 1,
                ..Outcomes::default()
            }
        );
        assert_eq!(h.trace.borrow().delivered.last(), Some(&presented));
    }
);

#[test]
fn a_fault_of_the_only_picture_redraws_at_rest() {
    for missed_extent in [false, true] {
        let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
        h.trace.borrow_mut().mismatch = missed_extent;
        h.trace.borrow_mut().hold_commits = missed_extent;
        h.frame(clock(0, 0, P)).unwrap();
        let picture = h.drawable.unwrap();
        let mut replies = vec![reply_to(
            picture,
            ReplyBody::Fault {
                command_index: None,
                reason: "command failed".into(),
            },
        )];
        if missed_extent {
            replies.push(reply_to(
                picture,
                ReplyBody::Presentation(Presentation::NotReported),
            ));
        }
        h.replies(&replies);
        h.trace.borrow_mut().mismatch = false;
        h.trace.borrow_mut().hold_commits = false;
        assert!(h.frame(clock(P, P, P)).unwrap().1.picture().is_some());
        assert!(!h.trace.borrow().delivered.iter().any(|r| matches!(
            r.body,
            ReplyBody::PresentSkipped { .. } | ReplyBody::Presentation(_)
        )));
        assert_eq!(h.mount.counts(), Outcomes::default());
    }
}

#[test]
fn unmount_retires_a_world_that_never_received_a_view() {
    let (mut handle, notices) = channel();
    let end = handle.end_window(WindowId::INITIAL, WallTime(1)).unwrap();
    let mut mount = Mount::open(
        Forecast::new(1.try_into().unwrap()).unwrap(),
        Recorder::new(1, Capabilities(0)),
        notices,
        Launch {
            at: WallTime(0),
            make: interim::ROW.make,
            args: "{}",
            kept: None,
            window: (),
            facts: facts(),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    handle.unmount(WallTime(2), true).unwrap();
    assert!(matches!(mount.turn(BOUND).unwrap(), Turn::Ended));
    assert!(mount.host().saved.is_some());
}

#[test]
fn a_silent_notifier_wakes_at_the_earliest_picture_expiry() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.trace.borrow_mut().earlier_expiry = Some((SubmissionId(1), 27));
    h.frame(clock(0, 0, P)).unwrap();
    assert!(matches!(
        h.mount.turn(BOUND).unwrap(),
        Turn::Wait(Next::Sleep(HostTime(27)))
    ));
    let t = h.trace.clone();
    h.trace.borrow_mut().on_update = Some(Box::new(move |_| {
        assert_eq!(t.borrow().deadlines.last(), Some(&Some(27)));
        t.borrow_mut().now = 27;
    }));
    assert!(h
        .mount
        .run(BOUND)
        .unwrap_err()
        .why
        .0
        .contains("presentation expiry"));
}

#[test]
fn a_binding_acquired_before_an_end_is_released_at_completion() {
    let (mut mount, handle, t) = script::open("{}", None, Format::Rgba8Unorm).unwrap();
    let handle = std::rc::Rc::new(handle);
    let sender = handle.clone();
    t.borrow_mut().after_binding = Some(Box::new(move || {
        let end = sender.end_window(WindowId::INITIAL, WallTime(1)).unwrap();
        assert_eq!(
            end.wait(Duration::ZERO),
            WindowEnd::TimedOut { first: true }
        );
    }));
    t.borrow_mut().update = Some(clock(0, 0, P));
    mount.turn(BOUND).unwrap();
    assert_eq!(t.borrow().releases_at_completion, [1]);
    assert!(t.borrow().frames.is_empty());
}

row!(
    refused_frame_drains_timing_from_the_replacement_before_carrying_stamps,
    seeded_replacement_drops_the_old_timing,
    "queued picture must close in its original generation",
    |bad| { check_loss_with_pending_timing(false, bad) }
);

row!(
    oldest_fault_with_a_timing_reply_closes_its_picture_without_carry,
    seeded_fault_without_its_terminal_timing_carries_stamps,
    "queued picture must close in its original generation",
    |bad| { check_loss_with_pending_timing(true, bad) }
);

fn check_loss_with_pending_timing(oldest_fault: bool, omit_timing: bool) {
    for hold_commits in [false, true] {
        let mut h = Host::new();
        h.frame(clock(0, 0, P)).unwrap();
        h.presented(h.drawable.unwrap(), HostTime(1));
        h.trace.borrow_mut().hold_commits = hold_commits;
        h.post(P, "set 2").unwrap();
        h.frame(clock(P, P, P)).unwrap();
        let pending = h.drawable.unwrap();
        let end = reply_to(pending, ReplyBody::Presentation(Presentation::NotReported));
        if oldest_fault {
            let mut replies = vec![reply_to(
                pending,
                ReplyBody::Fault {
                    command_index: None,
                    reason: "device lost".into(),
                },
            )];
            if !omit_timing {
                replies.push(end.clone());
            }
            replies.push(lost(pending));
            h.replies(&replies);
        } else {
            // The later refusal does not finish the earlier queued picture. The
            // closing executor gives that picture its terminal reply on recovery.
            h.post(2 * P, "set 3").unwrap();
            let mut trace = h.trace.borrow_mut();
            if !omit_timing {
                trace.during_recover.push(end.clone());
            }
            trace.replies.push(Reply {
                submission: SubmissionId(pending.submission.0 + 1),
                generation: pending.generation,
                body: ReplyBody::Refused(exact_gpu_device::Refusal {
                    command_index: 0,
                    reason: "later frame refused".into(),
                }),
            });
            drop(trace);
            h.frame(clock(2 * P, 2 * P, P)).unwrap();
        }
        let resume = 3 * P;
        h.trace.borrow_mut().hold_commits = false;
        h.post(resume, "set 4").unwrap();
        h.frame(clock(resume, resume, P)).unwrap();
        let replacement = h.drawable.unwrap();
        assert_eq!(replacement.generation, pending.generation + 1);
        h.presented(replacement, HostTime(resume + 1));
        let next = resume + P;
        h.frame(clock(next, next, P)).unwrap();
        h.presented(h.drawable.unwrap(), HostTime(next + 1));

        let trace = h.trace.borrow();
        let terminal: Vec<_> = trace
            .delivered
            .iter()
            .filter(|reply| **reply == end)
            .collect();
        assert_eq!(
            terminal.len(),
            1,
            "queued picture must close in its original generation"
        );
        assert_eq!(h.mount.counts().not_reported, 1);
        assert_eq!(h.mount.counts().unmeasured, 1);
        assert_eq!(h.mount.retained_stamps(), 0);
        let mut stamps = vec![(HostTime(resume), HostTime(next + 1))];
        if !oldest_fault {
            stamps.insert(0, (HostTime(2 * P), HostTime(resume + 1)));
        }
        assert_eq!(h.measurements, stamps);
    }
}

#[test]
fn refused_frame_then_window_end_settles_receipts_before_replacement() {
    let (mut h, pending) = unacknowledged_picture();
    {
        let mut t = h.trace.borrow_mut();
        t.during_window_close.push(reply_to(
            pending,
            ReplyBody::Presentation(Presentation::NotReported),
        ));
        t.replies.push(Reply {
            submission: SubmissionId(pending.submission.0 + 1),
            generation: pending.generation,
            body: ReplyBody::Refused(exact_gpu_device::Refusal {
                command_index: 0,
                reason: "later frame refused".into(),
            }),
        });
    }
    h.post(2 * P, "set 3").unwrap();
    h.frame(clock(2 * P, 2 * P, P)).unwrap();
    let end = h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
    h.mount.turn(BOUND).unwrap();
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    {
        let t = h.trace.borrow();
        assert_eq!(
            t.settled_at_close
                .iter()
                .filter(|reading| matches!(
                    reading,
                    Reading::Picture { id, outcome: Presentation::NotReported, .. }
                        if *id == pending.submission
                ))
                .count(),
            1,
            "terminal receipt must settle before native close"
        );
        assert!(!t.log.contains(&"open after end"));
    }
    h.handle
        .window(WindowId(2), script::Window::default(), facts(), WallTime(4))
        .unwrap();
    h.trace.borrow_mut().hold_commits = false;
    h.frame(clock(3 * P, 3 * P, P)).unwrap();
    let replacement = h.drawable.unwrap();
    assert_eq!(replacement.generation, pending.generation + 1);
    assert!(h.trace.borrow().log.contains(&"open after end"));
    h.presented(replacement, HostTime(3 * P + 1));
    assert_eq!(h.measurements, [(HostTime(2 * P), HostTime(3 * P + 1))]);
    assert_eq!(h.mount.counts().not_reported, 1);
    assert_eq!(h.mount.counts().unmeasured, 1);
    assert_eq!(h.mount.retained_stamps(), 0);
}

fn fault(d: Drawable) -> Reply {
    reply_to(
        d,
        ReplyBody::Fault {
            command_index: None,
            reason: "submission fault".into(),
        },
    )
}

fn unacknowledged_picture() -> (Host, Drawable) {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.presented(h.drawable.unwrap(), HostTime(1));
    h.trace.borrow_mut().hold_commits = true;
    h.post(P, "set 2").unwrap();
    h.frame(clock(P, P, P)).unwrap();
    let pending = h.drawable.unwrap();
    (h, pending)
}

#[test]
fn a_split_poll_fault_settles_the_buffered_not_reported_receipt() {
    let (mut h, pending) = unacknowledged_picture();
    let receipt = reply_to(pending, ReplyBody::Presentation(Presentation::NotReported));
    h.replies(std::slice::from_ref(&receipt));
    assert_eq!(h.mount.counts().not_reported, 0);
    h.replies(&[fault(pending), lost(pending)]);
    assert_eq!(h.mount.counts().not_reported, 1);
    assert_eq!(h.mount.counts().unmeasured, 1);
    assert_eq!(h.mount.retained_stamps(), 0);
    assert_eq!(
        h.trace
            .borrow()
            .delivered
            .iter()
            .filter(|r| **r == receipt)
            .count(),
        1
    );
    assert!(h.measurements.is_empty());
}

#[test]
fn a_polled_actual_time_supersedes_a_buffered_fallback_when_a_fault_arrives() {
    let (mut h, pending) = unacknowledged_picture();
    h.replies(&[reply_to(
        pending,
        ReplyBody::Presentation(Presentation::NotReported),
    )]);
    assert_eq!(h.mount.counts().not_reported, 0);
    let at = P + 17;
    let shown = reply_to(
        pending,
        ReplyBody::Presentation(Presentation::Presented { at }),
    );
    h.replies(&[fault(pending), shown.clone()]);
    assert_eq!(h.measurements, [(HostTime(P), HostTime(at))]);
    assert_eq!(h.mount.counts().not_reported, 0);
    assert!(h.trace.borrow().delivered.contains(&shown));
}

#[test]
fn a_buffered_actual_time_supersedes_a_polled_fallback_when_a_fault_arrives() {
    let at = P + 17;
    for fault_first in [false, true] {
        let (mut h, pending) = unacknowledged_picture();
        let shown = reply_to(
            pending,
            ReplyBody::Presentation(Presentation::Presented { at }),
        );
        h.replies(std::slice::from_ref(&shown));
        assert!(h.measurements.is_empty());
        let fallback = reply_to(pending, ReplyBody::Presentation(Presentation::NotReported));
        let mut batch = [fallback.clone(), fault(pending)];
        if fault_first {
            batch.reverse();
        }
        h.replies(&batch);
        assert_eq!(h.measurements, [(HostTime(P), HostTime(at))]);
        assert_eq!(h.mount.counts().presented, 2);
        assert_eq!(h.mount.counts().not_reported, 0);
        let t = h.trace.borrow();
        assert_eq!(
            t.delivered.iter().filter(|reply| **reply == shown).count(),
            1
        );
        assert!(!t.delivered.contains(&fallback));
        assert!(t.delivered.contains(&fault(pending)));
    }
}

fn present_index(h: &Host) -> u32 {
    let t = h.trace.borrow();
    let frame = &t.frames.last().unwrap().2;
    assert!(matches!(
        frame.picture(),
        Some(PresentTarget::Surface {
            surface: SURFACE,
            ..
        })
    ));
    frame.commands.len() as u32 - 1
}

#[test]
fn a_fault_and_its_mounted_skip_are_both_delivered_once() {
    // A fault at the present keeps its picture in either poll; an unindexed fault keeps it
    // only beside the skip that answers it.
    for (split, indexed) in [(false, true), (true, true), (false, false)] {
        let (mut h, pending) = unacknowledged_picture();
        let skip = reply_to(pending, ReplyBody::PresentSkipped { surface: SURFACE });
        let failure = reply_to(
            pending,
            ReplyBody::Fault {
                command_index: indexed.then(|| present_index(&h)),
                reason: "unsupported surface transform ROTATE_90".into(),
            },
        );
        if split {
            // The fault names the present in one poll, and its skip arrives in the next.
            h.replies(std::slice::from_ref(&failure));
            assert_eq!(h.mount.counts().skipped, 0);
            assert!(
                h.trace
                    .borrow()
                    .expiry_requests
                    .contains(&pending.submission),
                "a fault at the present must start its receipt's expiry"
            );
            h.replies(std::slice::from_ref(&skip));
        } else {
            h.replies(&[
                reply_to(pending, ReplyBody::Committed),
                skip.clone(),
                failure.clone(),
            ]);
        }
        assert_eq!(
            h.mount.counts().skipped,
            1,
            "split: {split}, indexed: {indexed}"
        );
        assert_eq!(h.mount.retained_stamps(), 1);
        let t = h.trace.borrow();
        assert_eq!(
            t.delivered.iter().filter(|reply| **reply == skip).count(),
            1
        );
        assert_eq!(
            t.delivered
                .iter()
                .filter(|reply| **reply == failure)
                .count(),
            1
        );
        assert_eq!(
            t.errors.as_slice(),
            [Refusal("unsupported surface transform ROTATE_90".into())]
        );
    }
}

#[test]
fn a_commit_resolves_a_buffered_fallback_against_the_polled_actual_time() {
    let at = P + 17;
    for committed_first in [true, false] {
        let (mut h, pending) = unacknowledged_picture();
        let fallback = reply_to(pending, ReplyBody::Presentation(Presentation::NotReported));
        h.replies(std::slice::from_ref(&fallback));
        assert!(h.measurements.is_empty());
        let shown = reply_to(
            pending,
            ReplyBody::Presentation(Presentation::Presented { at }),
        );
        let mut batch = [reply_to(pending, ReplyBody::Committed), shown.clone()];
        if !committed_first {
            batch.reverse();
        }
        h.replies(&batch);
        assert_eq!(
            h.measurements,
            [(HostTime(P), HostTime(at))],
            "commit first: {committed_first}"
        );
        assert_eq!(
            h.mount.counts(),
            Outcomes {
                presented: 2,
                ..Outcomes::default()
            }
        );
        let t = h.trace.borrow();
        assert_eq!(t.delivered.iter().filter(|r| **r == shown).count(), 1);
        assert!(!t.delivered.contains(&fallback));
    }
}

#[test]
fn a_late_skip_names_the_window_its_picture_was_drawn_for() {
    let replacement = SurfaceId(SURFACE.0 + 2);
    for buffered in [true, false] {
        let (mut h, pending) = unacknowledged_picture();
        let skip = reply_to(pending, ReplyBody::PresentSkipped { surface: SURFACE });
        if buffered {
            h.replies(std::slice::from_ref(&skip));
            assert_eq!(h.mount.counts().skipped, 0);
        }
        let end = h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
        h.mount.turn(BOUND).unwrap();
        assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
        h.trace.borrow_mut().attach_as = Some(replacement);
        h.handle
            .window(WindowId(2), script::Window::default(), facts(), WallTime(4))
            .unwrap();
        let mut late = vec![reply_to(pending, ReplyBody::Committed)];
        if !buffered {
            late.push(skip.clone());
        }
        h.replies(&late);
        assert_eq!(h.mount.counts().skipped, 1, "buffered: {buffered}");
        let skips: Vec<_> = h
            .trace
            .borrow()
            .delivered
            .iter()
            .filter(|r| matches!(r.body, ReplyBody::PresentSkipped { .. }))
            .cloned()
            .collect();
        assert_eq!(
            skips,
            [skip],
            "the skip must name the window its picture was drawn for"
        );
        h.trace.borrow_mut().hold_commits = false;
        let (_, frame) = h.frame(clock(2 * P, 2 * P, P)).unwrap();
        assert!(matches!(
            frame.picture(),
            Some(PresentTarget::Surface { surface, .. }) if *surface == replacement
        ));
        assert_eq!(h.drawable.unwrap().generation, pending.generation);
    }
}

#[test]
fn an_earlier_present_fault_does_not_withdraw_the_mounted_picture() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.presented(h.drawable.unwrap(), HostTime(1));
    h.trace.borrow_mut().earlier_present = true;
    h.post(P, "set 2").unwrap();
    let (_, frame) = h.frame(clock(P, P, P)).unwrap();
    let mut presents = frame
        .commands
        .iter()
        .enumerate()
        .filter_map(|(i, command)| match command {
            Command::Present {
                target: PresentTarget::Surface { surface, .. },
            } => Some((i, *surface)),
            _ => None,
        });
    let (first, other) = presents.next().unwrap();
    assert_ne!(other, SURFACE);
    assert_eq!(presents.next(), Some((first + 1, SURFACE)));
    assert!(presents.next().is_none());
    let d = h.drawable.unwrap();
    let failed = reply_to(
        d,
        ReplyBody::Fault {
            command_index: Some(first as u32),
            reason: "earlier surface lost".into(),
        },
    );
    h.replies(std::slice::from_ref(&failed));
    let shown = reply_to(
        d,
        ReplyBody::Presentation(Presentation::Presented { at: P + 17 }),
    );
    h.replies(std::slice::from_ref(&shown));
    assert_eq!(h.measurements, [(HostTime(P), HostTime(P + 17))]);
    let t = h.trace.borrow();
    assert!(t.delivered.contains(&failed));
    assert_eq!(t.delivered.last(), Some(&shown));
}

#[test]
fn detach_loss_settles_a_buffered_picture_before_native_close() {
    let (mut h, pending) = unacknowledged_picture();
    let at = P + 17;
    h.presented(pending, HostTime(at));
    assert!(h.measurements.is_empty());
    h.trace.borrow_mut().lose_at_end = true;
    let end = h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
    h.mount.turn(BOUND).unwrap();
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    assert!(matches!(
        h.trace.borrow().settled_at_close.as_slice(),
        [Reading::Picture { id, outcome: Presentation::Presented { at: shown }, .. },
         Reading::Input { stamp: HostTime(P), shown: HostTime(input_shown) }]
            if *id == pending.submission && *shown == at && *input_shown == at
    ));
}

#[test]
fn clean_unmount_settles_a_buffered_picture_before_detach() {
    let (mut h, pending) = unacknowledged_picture();
    let at = P + 17;
    h.presented(pending, HostTime(at));
    assert!(h.measurements.is_empty());
    h.handle.unmount(WallTime(3), false).unwrap();
    assert!(matches!(h.mount.turn(BOUND).unwrap(), Turn::Ended));
    assert!(matches!(
        h.trace.borrow().settled_at_close.as_slice(),
        [Reading::Picture { id, outcome: Presentation::Presented { at: shown }, .. },
         Reading::Input { stamp: HostTime(P), shown: HostTime(input_shown) }]
            if *id == pending.submission && *shown == at && *input_shown == at
    ));
    assert_eq!(h.mount.counts().presented, 2);
    assert_eq!(h.mount.counts().unmeasured, 0);
    assert_eq!(h.mount.retained_stamps(), 0);
}

#[test]
fn terminal_surface_skip_settles_only_the_mounted_picture() {
    for recover in [false, true] {
        let (mut h, pending) = unacknowledged_picture();
        let skip = reply_to(pending, ReplyBody::PresentSkipped { surface: SURFACE });
        h.post(2 * P, "set 3").unwrap();
        h.frame(clock(2 * P, 2 * P, P)).unwrap();
        let next = h.drawable.unwrap();
        assert_ne!(next.submission, pending.submission);
        let earlier = reply_to(
            next,
            ReplyBody::PresentSkipped {
                surface: SurfaceId(SURFACE.0 + 1),
            },
        );
        {
            let mut t = h.trace.borrow_mut();
            let terminal = if recover {
                &mut t.during_recover
            } else {
                &mut t.during_window_close
            };
            terminal.extend([earlier.clone(), skip.clone(), skip.clone()]);
        }
        h.replies(&[lost(pending)]);
        if !recover {
            h.handle.unmount(WallTime(3), false).unwrap();
        }
        h.mount.turn(BOUND).unwrap();
        assert_eq!(h.mount.counts().skipped, 1);
        let t = h.trace.borrow();
        assert_eq!(
            t.delivered.iter().filter(|reply| **reply == skip).count(),
            1
        );
        assert!(!t.delivered.contains(&earlier));
        assert_eq!(t.events.contains(&Event::Recover), recover);
        assert_eq!(h.mount.retained_stamps(), 2 * usize::from(recover));
    }
}

// An omitted present and then a successor that presents, neither acknowledged, with the
// successor's actual time ready for the generation's terminal receipts.
fn omitted_then_shown(shown: u64) -> (Host, Drawable) {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.presented(h.drawable.unwrap(), HostTime(1));
    {
        let mut t = h.trace.borrow_mut();
        t.hold_commits = true;
        t.mismatch = true;
    }
    h.post(P, "set 2").unwrap();
    assert!(h.frame(clock(P, P, P)).unwrap().1.picture().is_none());
    h.trace.borrow_mut().mismatch = false;
    h.post(2 * P, "set 3").unwrap();
    assert!(h
        .frame(clock(2 * P, 2 * P, P))
        .unwrap()
        .1
        .picture()
        .is_some());
    let successor = h.drawable.unwrap();
    let receipt = reply_to(
        successor,
        ReplyBody::Presentation(Presentation::Presented { at: shown }),
    );
    let mut t = h.trace.borrow_mut();
    t.during_recover.push(receipt.clone());
    t.during_window_close.push(receipt);
    drop(t);
    (h, successor)
}

fn both_inputs_at(readings: &[Reading], shown: u64) -> bool {
    [P, 2 * P].into_iter().all(|stamp| {
        readings.contains(&Reading::Input {
            stamp: HostTime(stamp),
            shown: HostTime(shown),
        })
    })
}

#[test]
fn a_refused_replacement_measures_omitted_input_at_the_retiring_successors_time() {
    let shown = 2 * P + 17;
    let (mut h, successor) = omitted_then_shown(shown);
    h.replies(&[lost(successor)]);
    h.trace.borrow_mut().refuse_rotated_attach = true;
    assert!(h.mount.turn(BOUND).unwrap_err().why.0.contains("ROTATE_90"));
    let t = h.trace.borrow();
    assert!(
        both_inputs_at(t.at_refused_attach.as_ref().unwrap(), shown),
        "the retiring generation must settle before the replacement attaches: {:?}",
        t.at_refused_attach
    );
    assert!(!t.events.contains(&Event::Recover));
    assert_eq!(h.mount.counts().unmeasured, 0);
    assert_eq!(h.mount.retained_stamps(), 0);
}

#[test]
fn terminal_unmount_after_loss_measures_omitted_input_at_the_successors_time() {
    let shown = 2 * P + 17;
    let (mut h, successor) = omitted_then_shown(shown);
    h.replies(&[lost(successor)]);
    h.handle.unmount(WallTime(3), false).unwrap();
    assert!(matches!(h.mount.turn(BOUND).unwrap(), Turn::Ended));
    let t = h.trace.borrow();
    assert!(
        both_inputs_at(&t.readings, shown),
        "terminal close must measure the omitted present's input: {:?}",
        t.readings
    );
    assert!(!t.events.contains(&Event::Recover));
    assert_eq!(h.mount.counts().unmeasured, 0);
    assert_eq!(h.mount.retained_stamps(), 0);
}

#[test]
fn unmount_between_windows_measures_a_buffered_timestamp() {
    let (mut h, pending) = unacknowledged_picture();
    let at = P + 17;
    let shown = reply_to(
        pending,
        ReplyBody::Presentation(Presentation::Presented { at }),
    );
    h.replies(std::slice::from_ref(&shown));
    let end = h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
    h.mount.turn(BOUND).unwrap();
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    assert!(
        h.trace.borrow().readings.is_empty(),
        "a live end keeps the receipt for its commit"
    );
    h.handle.unmount(WallTime(4), false).unwrap();
    assert!(matches!(h.mount.turn(BOUND).unwrap(), Turn::Ended));
    let t = h.trace.borrow();
    assert!(
        t.readings.contains(&Reading::Input {
            stamp: HostTime(P),
            shown: HostTime(at)
        }),
        "unmount must measure the buffered timestamp: {:?}",
        t.readings
    );
    assert_eq!(t.delivered.iter().filter(|r| **r == shown).count(), 1);
    assert_eq!(h.mount.counts().presented, 2);
    assert_eq!(h.mount.counts().unmeasured, 0);
    assert_eq!(h.mount.retained_stamps(), 0);
}

#[test]
fn recovery_measures_omitted_input_at_the_retiring_successors_time() {
    let shown = 2 * P + 17;
    let (mut h, successor) = omitted_then_shown(shown);
    h.replies(&[lost(successor)]);
    h.trace.borrow_mut().hold_commits = false;
    h.frame(clock(3 * P, 3 * P, P)).unwrap();
    let replacement = h.drawable.unwrap();
    assert_eq!(replacement.generation, successor.generation + 1);
    h.presented(replacement, HostTime(3 * P + 17));
    h.measurements.sort_unstable_by_key(|(stamp, _)| stamp.0);
    assert_eq!(
        h.measurements,
        [
            (HostTime(P), HostTime(shown)),
            (HostTime(2 * P), HostTime(shown))
        ]
    );
    assert_eq!(h.mount.retained_stamps(), 0);
}

fn refuse_later_frame(h: &mut Host, pending: Drawable) {
    h.trace.borrow_mut().replies.push(Reply {
        submission: SubmissionId(pending.submission.0 + 1),
        generation: pending.generation,
        body: ReplyBody::Refused(exact_gpu_device::Refusal {
            command_index: 0,
            reason: "later frame refused".into(),
        }),
    });
    h.post(2 * P, "set 3").unwrap();
    h.frame(clock(2 * P, 2 * P, P)).unwrap();
}

#[test]
fn a_window_end_waits_for_the_generation_retained_after_recovery_refusal() {
    let (mut h, pending) = unacknowledged_picture();
    refuse_later_frame(&mut h, pending);
    let Host {
        mut mount,
        handle,
        trace,
        ..
    } = h;
    let end = std::rc::Rc::new(std::cell::RefCell::new(None));
    let request = end.clone();
    trace.borrow_mut().refuse_recovery = Some(Box::new(move || {
        let wait = handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
        assert_eq!(
            wait.wait(Duration::ZERO),
            WindowEnd::TimedOut { first: true }
        );
        *request.borrow_mut() = Some((wait, handle));
    }));
    assert!(mount
        .turn(BOUND)
        .unwrap_err()
        .why
        .0
        .contains("ERROR_OUT_OF_HOST_MEMORY"));
    let end = end.borrow();
    assert_eq!(
        end.as_ref().unwrap().0.wait(Duration::ZERO),
        WindowEnd::Completed
    );
    let t = trace.borrow();
    let closed = t
        .log
        .iter()
        .position(|event| *event == "native closed")
        .expect("terminal teardown must close the executor's retained window");
    let completed = t
        .log
        .iter()
        .position(|event| *event == "completion")
        .unwrap();
    assert!(closed < completed, "{:?}", t.log);
}

#[test]
fn recovery_delivers_the_retiring_readback_before_the_world_recovers() {
    let (mut h, pending) = unacknowledged_picture();
    let readback = reply_to(
        pending,
        ReplyBody::Readback {
            id: 3,
            width: 1,
            height: 1,
            format: Format::Rgba8Unorm,
            bytes: vec![5, 6, 7, 255],
        },
    );
    h.trace.borrow_mut().during_recover.push(readback.clone());
    refuse_later_frame(&mut h, pending);
    h.mount.turn(BOUND).unwrap();
    let t = h.trace.borrow();
    assert_eq!(t.delivered.iter().filter(|r| **r == readback).count(), 1);
    let received = t
        .log
        .iter()
        .position(|event| *event == "readback delivered")
        .unwrap();
    let recovered = t
        .log
        .iter()
        .position(|event| *event == "recover event")
        .unwrap();
    assert!(received < recovered, "{:?}", t.log);
}

#[test]
fn recovery_reports_and_delivers_the_retiring_present_fault() {
    let (mut h, pending) = unacknowledged_picture();
    let reason = "vkQueuePresentKHR: ERROR_OUT_OF_HOST_MEMORY";
    let failure = reply_to(
        pending,
        ReplyBody::Fault {
            command_index: Some(present_index(&h)),
            reason: reason.into(),
        },
    );
    h.trace.borrow_mut().during_recover.push(failure.clone());
    refuse_later_frame(&mut h, pending);
    h.mount.turn(BOUND).unwrap();
    let t = h.trace.borrow();
    assert!(t.events.contains(&Event::Recover));
    assert_eq!(
        t.delivered.iter().filter(|r| **r == failure).count(),
        1,
        "the world must receive the retiring fault"
    );
    assert!(
        t.errors.contains(&Refusal(reason.into())),
        "the host must report the retiring fault: {:?}",
        t.errors
    );
}

#[test]
fn refused_replacement_transform_keeps_the_retiring_picture_receipt() {
    let (mut h, pending) = unacknowledged_picture();
    let at = P + 17;
    let shown = reply_to(
        pending,
        ReplyBody::Presentation(Presentation::Presented { at }),
    );
    h.trace.borrow_mut().during_recover.push(shown.clone());
    refuse_later_frame(&mut h, pending);
    h.trace.borrow_mut().refuse_rotated_attach = true;
    assert!(h.mount.turn(BOUND).unwrap_err().why.0.contains("ROTATE_90"));
    let t = h.trace.borrow();
    assert_eq!(t.delivered.iter().filter(|r| **r == shown).count(), 1);
    assert!(t.readings.contains(&Reading::Input {
        stamp: HostTime(P),
        shown: HostTime(at)
    }));
    assert!(!t.events.contains(&Event::Recover));
}

#[test]
fn a_same_poll_fault_keeps_the_actual_present_time() {
    let at = P + 17;
    for reversed in [false, true] {
        let (mut h, pending) = unacknowledged_picture();
        let receipt = reply_to(
            pending,
            ReplyBody::Presentation(Presentation::Presented { at }),
        );
        let mut replies = [receipt.clone(), fault(pending)];
        if reversed {
            replies.reverse();
        }
        h.replies(&replies);
        assert_eq!(h.measurements, [(HostTime(P), HostTime(at))]);
        assert_eq!(h.mount.counts().presented, 2);
        assert_eq!(h.mount.retained_stamps(), 0);
        assert_eq!(
            h.trace
                .borrow()
                .delivered
                .iter()
                .filter(|r| **r == receipt)
                .count(),
            1
        );
    }
}

#[test]
fn the_world_uses_the_first_target_with_an_unknown_period() {
    let mut h = Host::new();
    let first = clock(0, 0, 0);
    let (answer, _) = h.frame(first).unwrap();
    assert!(answer.picture.is_some());
    assert_eq!(answer.next, Next::Frame);
    h.frame(clock(P, P, P)).unwrap();
    assert_eq!(h.trace.borrow().clocks, [first, clock(P, P, P)]);
}

#[test]
fn a_retiring_refusal_measures_its_input_at_the_successors_time() {
    let at = 2 * P + 17;
    for refusal_first in [true, false] {
        let (mut h, refused) = unacknowledged_picture();
        h.post(2 * P, "set 3").unwrap();
        h.frame(clock(2 * P, 2 * P, P)).unwrap();
        let shown = h.drawable.unwrap();
        let refusal = ReplyBody::Refused(exact_gpu_device::Refusal {
            command_index: 0,
            reason: "retiring frame refused".into(),
        });
        let mut retiring = vec![
            reply_to(refused, refusal),
            reply_to(
                shown,
                ReplyBody::Presentation(Presentation::Presented { at }),
            ),
        ];
        if !refusal_first {
            retiring.reverse();
        }
        h.trace.borrow_mut().during_recover.extend(retiring);
        h.replies(&[lost(shown)]);
        h.mount.turn(BOUND).unwrap();
        let t = h.trace.borrow();
        assert!(t.events.contains(&Event::Recover));
        assert!(
            both_inputs_at(&t.readings, at),
            "a retiring refusal must measure its input at its successor's time \
             (refusal first: {refusal_first}): {:?}",
            t.readings
        );
        assert_eq!(h.mount.retained_stamps(), 0);
    }
}

#[test]
fn a_loss_keeps_a_buffered_fallback_for_the_retiring_replies() {
    let at = P + 17;
    for answered in [true, false] {
        let (mut h, pending) = unacknowledged_picture();
        let fallback = reply_to(pending, ReplyBody::Presentation(Presentation::NotReported));
        h.replies(std::slice::from_ref(&fallback));
        let shown = reply_to(
            pending,
            ReplyBody::Presentation(Presentation::Presented { at }),
        );
        if answered {
            h.trace.borrow_mut().during_recover.push(shown.clone());
        } else {
            h.trace.borrow_mut().refuse_rotated_attach = true;
        }
        h.replies(&[lost(pending)]);
        assert_eq!(h.mount.counts().not_reported, 0, "answered: {answered}");
        let turn = h.mount.turn(BOUND);
        let t = h.trace.borrow();
        if answered {
            turn.unwrap();
            assert!(
                t.readings.contains(&Reading::Input {
                    stamp: HostTime(P),
                    shown: HostTime(at)
                }),
                "recovery must measure the retiring actual time: {:?}",
                t.readings
            );
            assert_eq!(t.delivered.iter().filter(|r| **r == shown).count(), 1);
            assert!(!t.delivered.contains(&fallback));
            assert_eq!(h.mount.counts().presented, 2);
        } else {
            assert!(turn.unwrap_err().why.0.contains("ROTATE_90"));
            assert!(
                t.at_refused_attach
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|r| matches!(
                        r,
                        Reading::Picture { id, outcome: Presentation::NotReported, .. }
                            if *id == pending.submission
                    )),
                "the fallback must settle before the replacement attaches: {:?}",
                t.at_refused_attach
            );
            assert_eq!(h.mount.counts().not_reported, 1);
        }
    }
}

#[test]
fn a_companion_skip_after_a_replacement_window_reaches_the_world_once() {
    let (mut h, pending) = unacknowledged_picture();
    h.replies(&[
        reply_to(pending, ReplyBody::Committed),
        reply_to(
            pending,
            ReplyBody::Presentation(Presentation::PresentSkipped),
        ),
    ]);
    assert_eq!(h.mount.counts().skipped, 1);
    let end = h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
    h.mount.turn(BOUND).unwrap();
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    let replacement = SurfaceId(SURFACE.0 + 2);
    h.trace.borrow_mut().attach_as = Some(replacement);
    h.handle
        .window(WindowId(2), script::Window::default(), facts(), WallTime(4))
        .unwrap();
    // More pictures settle on the replacement than may wait unanswered.
    h.trace.borrow_mut().hold_commits = false;
    let presented = h.mount.counts().presented;
    for i in 2..MAX_PICTURES as u64 + 3 {
        let (_, frame) = h.frame(clock(i * P, i * P, P)).unwrap();
        assert!(matches!(
            frame.picture(),
            Some(PresentTarget::Surface { surface, .. }) if *surface == replacement
        ));
        h.presented(h.drawable.unwrap(), HostTime(i * P + 1));
    }
    assert_eq!(
        h.mount.counts().presented,
        presented + MAX_PICTURES as u64 + 1
    );
    let companion = reply_to(pending, ReplyBody::PresentSkipped { surface: SURFACE });
    let independent = reply_to(
        pending,
        ReplyBody::PresentSkipped {
            surface: SurfaceId(SURFACE.0 + 1),
        },
    );
    h.replies(&[companion.clone(), independent.clone()]);
    let t = h.trace.borrow();
    let count = |reply: &Reply| t.delivered.iter().filter(|r| *r == reply).count();
    assert_eq!(
        count(&companion),
        1,
        "the companion skip must not reach the world again"
    );
    assert_eq!(count(&independent), 1);
    assert_eq!(h.mount.counts().skipped, 1);
}

#[test]
fn clean_unmount_measures_an_omitted_present_before_detach() {
    let shown = 2 * P + 17;
    let (mut h, successor) = omitted_then_shown(shown);
    h.replies(&[reply_to(
        successor,
        ReplyBody::Presentation(Presentation::Presented { at: shown }),
    )]);
    assert!(h.measurements.is_empty());
    h.handle.unmount(WallTime(3), false).unwrap();
    assert!(matches!(h.mount.turn(BOUND).unwrap(), Turn::Ended));
    let t = h.trace.borrow();
    assert!(t.log.contains(&"detach"));
    assert!(
        both_inputs_at(&t.settled_at_close, shown),
        "both inputs must be measured before the native detach: {:?}",
        t.settled_at_close
    );
    assert_eq!(h.mount.counts().unmeasured, 0);
    assert_eq!(h.mount.retained_stamps(), 0);
}
