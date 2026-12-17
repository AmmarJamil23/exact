use super::*;

fn wheel(target: Target, run: u64, value: &str) -> Event {
    native(target, NativeEvent::Wheel, run, value)
}

#[test]
fn scroll_coalesce_interleaved_wheel_burst() {
    check_triplets("1,0,none,0");
    check_triplets("0,0,changed,0");
}

fn check_triplets(fields: &str) {
    let (worker, release, log) = held_clock_worker(64, (1..).map(f64::from));
    let tick = |node, value: &str| wheel(Target::new(4, node, 1), 3, value);
    for i in 0..256 {
        for (node, sequence) in [(7, 1), (8, 2)] {
            let event = tick(node, &format!("{i},2,0,-3,{fields}"));
            assert_eq!(worker.post_pointer_coalesced(event), Ok((sequence, i > 0)));
        }
        assert_eq!(worker.post_scroll_or_wake(motion(1, 4, i.into())), Ok(3));
        assert_eq!(worker.mailbox.shared.state.lock().unwrap().queue.len(), 3);
    }
    release.send(()).unwrap();
    barrier(&worker);
    let summed = |node| tick(node, &format!("255.0,2.0,0.0,-768.0,{fields}"));
    assert_eq!(
        log.try_iter().collect::<Vec<_>>(),
        [
            format!("766 {:?}", summed(7)),
            format!("767 {:?}", summed(8)),
            format!("768 {:?}", motion(1, 4, 255.)),
        ]
    );
}

#[test]
fn interleaved_motion_stops_at_a_press_or_scroll_completion() {
    let (worker, release, _log) = held_clock_worker(64, (1..).map(f64::from));
    let target = Target::new(4, 7, 1);
    let (record, value) = scroll_observation(1, 1, target, 90., 900., true);
    let tick = || wheel(target, 3, "1,2,0,-3,0,0,changed,0");
    for edge in [Event::Press { node: 7 }, Event::Observed { record, value }] {
        let (first, _) = worker.post_pointer_coalesced(moved(7, 1)).unwrap();
        worker.post_pointer_coalesced(tick()).unwrap();
        worker.post_scroll_coalesced(motion(1, 4, 2.)).unwrap();
        assert_eq!(
            worker.post_pointer_coalesced(moved(7, 3)),
            Ok((first, true))
        );
        let boundary = match edge {
            Event::Press { .. } => worker.post(edge),
            _ => worker.post_scroll_coalesced(edge),
        }
        .unwrap();
        assert_eq!(
            worker.post_pointer_coalesced(tick()),
            Ok((boundary + 1, false))
        );
        assert_eq!(
            worker.post_pointer_coalesced(moved(7, 4)),
            Ok((boundary + 2, false))
        );
        assert_eq!(
            worker.post_scroll_coalesced(motion(1, 4, 5.)),
            Ok(boundary + 3)
        );
    }
    release.send(()).unwrap();
    barrier(&worker);
}

#[test]
fn wheel_boundaries_on_another_listener_end_the_motion_tail() {
    let (worker, release, _log) = held_clock_worker(64, (1..).map(f64::from));
    let a = Target::new(4, 7, 1);
    let b = Target::new(4, 8, 1);
    let changed = "1,2,0,-3,0,0,changed,0";
    for edge in [
        wheel(b, 4, changed),
        wheel(b, 3, "1,2,0,0,0,0,ended,0"),
        wheel(b, 3, "1,2,0,-3,0,1,changed,0"),
        native(b, NativeEvent::HistorySwipe, 3, "1,2,0.5,changed,back"),
    ] {
        worker.post_pointer_coalesced(wheel(a, 3, changed)).unwrap();
        let (boundary, _) = worker.post_pointer_coalesced(edge).unwrap();
        worker.post_scroll_or_wake(motion(1, 4, 10.)).unwrap();
        assert_eq!(
            worker.post_pointer_coalesced(wheel(a, 3, changed)),
            Ok((boundary + 2, false))
        );
        worker.post(Event::Back).unwrap();
    }
    release.send(()).unwrap();
    barrier(&worker);
}
