use exact_game_core::{data, Player};
use exact_game_net::{Commands, Controls, Error, Frame, Prediction, Sample, WINDOW};

fn movement(step: i8) -> Controls {
    Controls {
        movement: [step, 0],
        ..Controls::default()
    }
}

#[test]
fn seeded_gaps_duplicates_and_unsupported_buttons_never_enter_the_queue() {
    let mut server = Commands::default();
    let valid = Sample {
        sequence: 1,
        controls: movement(32),
    };
    let packet = data::encode(&valid);
    assert_eq!(packet.len(), 18);
    assert_eq!(server.receive(&packet[..17], 1), Err(Error::Invalid));
    let mut padded = packet.clone();
    padded.push(0);
    assert_eq!(server.receive(&padded, 1), Err(Error::Invalid));
    for false_input in [
        Sample {
            sequence: 2,
            ..valid
        },
        Sample {
            controls: Controls {
                pressed: 2,
                ..movement(16)
            },
            ..valid
        },
        Sample {
            controls: Controls {
                held: 4,
                ..movement(16)
            },
            ..valid
        },
        Sample {
            controls: movement(i8::MIN),
            ..valid
        },
    ] {
        assert!(server.receive(&data::encode(&false_input), 1).is_err());
    }
    server.receive(&packet, 1).unwrap();
    assert_eq!(server.receive(&packet, 1), Err(Error::Sequence));
    assert_eq!(server.step(), valid);
    assert_eq!(server.step().sequence, 1);
}

#[test]
fn held_motion_expires_and_a_tap_and_mouse_delta_only_run_once() {
    let mut server = Commands::default();
    let first = Sample {
        sequence: 1,
        controls: Controls {
            pressed: 1,
            held: 2,
            look: [91, -23],
            ..movement(72)
        },
    };
    server.receive(&data::encode(&first), 3).unwrap();
    assert_eq!(server.step(), first);
    for _ in 0..3 {
        assert_eq!(
            server.step().controls,
            Controls {
                held: 2,
                ..movement(72)
            }
        );
    }
    assert_eq!(server.step().controls, Controls::default());
}

#[test]
fn seeded_unearned_ack_or_skipped_tick_leaves_prediction_unchanged() {
    let mut client = Prediction::new(Player(1), 100).unwrap();
    let input = client.push(movement(1)).unwrap();
    let original = client;
    let good = Frame {
        tick: 101,
        players: [Sample::default(), input],
    };
    for bad in [
        Frame { tick: 102, ..good },
        Frame {
            players: [
                Sample::default(),
                Sample {
                    sequence: 2,
                    ..input
                },
            ],
            ..good
        },
    ] {
        assert!(client.confirm(bad).is_err());
        assert_eq!(client, original);
    }
    assert!(!client.confirm(good).unwrap());
    assert_eq!(client.pending().len(), 0);
    assert!(client.confirm(good).is_err());
    assert!(Prediction::new(Player(2), 0).is_err());
}

#[test]
fn prediction_stops_at_the_bound_then_replays_only_the_unconfirmed_suffix() {
    let mut local = Prediction::new(Player(0), 0).unwrap();
    let mut remote = Commands::default();
    for n in 0..WINDOW {
        let input = local.push(movement(n as i8)).unwrap();
        remote.receive(&data::encode(&input), 0).unwrap();
    }
    assert_eq!(local.push(Controls::default()), Err(Error::Full));
    let extra = Sample {
        sequence: WINDOW as u32 + 1,
        controls: movement(8),
    };
    assert_eq!(remote.receive(&data::encode(&extra), 0), Err(Error::Full));
    let mut restored: Prediction = data::decode(&data::encode(&local)).unwrap();
    let changed = Sample {
        sequence: 1,
        controls: Controls {
            pressed: 1,
            ..movement(22)
        },
    };
    let first = remote.step();
    assert!(restored
        .confirm(Frame {
            tick: 1,
            players: [first, changed]
        })
        .unwrap());
    let expected = (first.sequence as usize..WINDOW)
        .map(|i| [movement(i as i8), movement(22)])
        .collect::<Vec<_>>();
    assert_eq!(restored.pending().collect::<Vec<_>>(), expected);
    remote.receive(&data::encode(&extra), 0).unwrap();
    assert_eq!(restored.push(movement(8)).unwrap(), extra);
}

#[test]
fn seeded_gap_at_end_of_batch_cannot_partially_commit_or_play() {
    use exact_game_net::Room;
    let mut server = Room::new(0);
    let mut p = Prediction::new(Player(1), 0).unwrap();
    let mut live = 0;
    let mut committed = 0;
    let input = p.push(movement(10)).unwrap();
    let wire = data::encode(&input);
    assert_eq!(server.receive(Player(2), &wire, 0), Err(Error::Invalid));
    server.receive(Player(1), &wire, 0).unwrap();
    let step = |n: &mut i32, pair: [Controls; 2]| {
        *n += i32::from(pair[1].movement[0]) + 1;
    };
    step(&mut live, p.latest().unwrap());
    let a = server.step().unwrap();
    let b = server.step().unwrap();
    let original = p;
    let gap = Frame { tick: 3, ..b };
    assert!(p
        .reconcile(&mut committed, &mut live, &[a, gap], step, |n| *n)
        .is_err());
    assert_eq!(p, original);
    assert_eq!((committed, live), (0, 11));
    assert_eq!(
        p.reconcile(&mut committed, &mut live, &[a], step, |_| panic!(
            "matching frame needs no copy"
        ))
        .unwrap(),
        None
    );
    assert_eq!((committed, live), (11, 11));
    p.push(movement(-2)).unwrap();
    assert_eq!(
        p.reconcile(&mut committed, &mut live, &[b], step, |n| *n)
            .unwrap(),
        Some(1)
    );
    assert_eq!((committed, live), (22, 21));
}

#[test]
fn burst_of_holds_advances_once_and_preserves_individual_taps() {
    let mut server = Commands::default();
    for n in 1..=9 {
        let input = Sample {
            sequence: n,
            controls: Controls {
                pressed: u32::from(n == 1 || n == 5),
                ..movement(30)
            },
        };
        server.receive(&data::encode(&input), 1).unwrap();
    }
    let first = server.step();
    assert_eq!((first.sequence, first.controls.pressed), (4, 1));
    let second = server.step();
    assert_eq!((second.sequence, second.controls.pressed), (7, 1));
    assert_eq!(server.step().sequence, 8);
}

#[test]
fn a_mouse_burst_preserves_total_rotation_and_stops_before_overflow() {
    let mut server = Commands::default();
    let deltas = [100, 200, 300, 32_767, 80, 80];
    for (i, x) in deltas.into_iter().enumerate() {
        let sample = Sample {
            sequence: i as u32 + 1,
            controls: Controls {
                look: [x, -10],
                ..movement(7)
            },
        };
        server.receive(&data::encode(&sample), 0).unwrap();
    }
    let combined = server.step();
    assert_eq!((combined.sequence, combined.controls.look), (3, [600, -30]));
    assert_eq!(server.step().controls.look, [32_767, -10]);
    assert_eq!(server.step().controls.look, [80, -10]);
}

#[test]
fn end_of_clock_and_regressing_ack_refuse_before_changing_the_window() {
    use exact_game_net::Room;
    assert_eq!(Room::new(u32::MAX).step(), Err(Error::Sequence));
    let mut client = Prediction::new(Player(0), 81).unwrap();
    let first = client.push(movement(26)).unwrap();
    let frame = Frame {
        tick: 82,
        players: [first, Sample::default()],
    };
    assert!(!client.confirm(frame).unwrap());
    client.push(movement(51)).unwrap();
    let saved = client;
    assert_eq!(
        client.confirm(Frame {
            tick: 83,
            ..Frame::default()
        }),
        Err(Error::Sequence)
    );
    assert_eq!(client, saved);
}
