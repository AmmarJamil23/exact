use exact_game_core::{data, Player};
use exact_game_net::{Commands, Controls, Error, Frame, Inputs, Prediction, Sample, Seats, WINDOW};

fn pair(samples: [Sample; 2]) -> data::Seq<Sample, 4> {
    let mut players = data::Seq::new();
    for s in samples {
        players.push(s).unwrap();
    }
    players
}

fn edit(f: &mut Frame, slot: usize, update: impl FnOnce(&mut Sample)) {
    let mut samples = [f.players[0], f.players[1]];
    update(&mut samples[slot]);
    f.players = pair(samples);
}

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
    let mut client = Prediction::new(Seats::Two, Player(1), 100, 1).unwrap();
    let input = client.push(movement(1)).unwrap();
    let original = client;
    let good = Frame {
        tick: 101,
        players: pair([Sample::default(), input]),
    };
    for bad in [
        Frame { tick: 102, ..good },
        Frame {
            players: pair([
                Sample::default(),
                Sample {
                    sequence: 2,
                    ..input
                },
            ]),
            ..good
        },
    ] {
        assert!(client.confirm(bad).is_err());
        assert_eq!(client, original);
    }
    assert!(!client.confirm(good).unwrap());
    assert_eq!(client.pending().len(), 0);
    assert!(client.confirm(good).is_err());
    assert!(Prediction::new(Seats::Two, Player(2), 0, 1).is_err());
}

#[test]
fn prediction_stops_at_the_bound_then_replays_only_the_unconfirmed_suffix() {
    let mut local = Prediction::new(Seats::Two, Player(0), 0, 1).unwrap();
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
            players: pair([first, changed])
        })
        .unwrap());
    let expected = (first.sequence as usize..WINDOW)
        .map(|i| [movement(i as i8), movement(22), movement(0), movement(0)])
        .collect::<Vec<_>>();
    assert_eq!(restored.pending().collect::<Vec<_>>(), expected);
    remote.receive(&data::encode(&extra), 0).unwrap();
    assert_eq!(restored.push(movement(8)).unwrap(), extra);
}

#[test]
fn seeded_gap_at_end_of_batch_cannot_partially_commit_or_play() {
    use exact_game_net::Room;
    let mut server = Room::new(Seats::Two, 0, 0);
    let mut p = Prediction::new(Seats::Two, Player(1), 0, 1).unwrap();
    let mut live = 0;
    let mut committed = 0;
    let input = p.push(movement(10)).unwrap();
    let wire = data::encode(&input);
    assert_eq!(server.receive(Player(2), &wire), Err(Error::Invalid));
    server.receive(Player(1), &wire).unwrap();
    let step = |n: &mut i32, pair: Inputs| {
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
    assert_eq!(
        Room::new(Seats::Two, u32::MAX, 0).step(),
        Err(Error::Sequence)
    );
    let mut client = Prediction::new(Seats::Two, Player(0), 81, 1).unwrap();
    let first = client.push(movement(26)).unwrap();
    let frame = Frame {
        tick: 82,
        players: pair([first, Sample::default()]),
    };
    assert!(!client.confirm(frame).unwrap());
    client.push(movement(51)).unwrap();
    let saved = client;
    assert_eq!(
        client.confirm(Frame {
            tick: 83,
            players: pair([Sample::default(); 2])
        }),
        Err(Error::Sequence)
    );
    assert_eq!(client, saved);
}

#[test]
fn seeded_invalid_axes_and_flags_leave_both_states_and_sequences_untouched() {
    let mut client = Prediction::new(Seats::Two, Player(0), 0, 1).unwrap();
    let invalid = [
        movement(-128),
        Controls {
            pressed: 2,
            ..movement(0)
        },
        Controls {
            held: 4,
            ..movement(0)
        },
    ];
    let first = client.push(movement(22)).unwrap();
    let original = client;
    let begin = Frame {
        tick: 1,
        players: pair([first, Sample::default()]),
    };
    for controls in invalid {
        for slot in 0..2 {
            let mut bad = Frame { tick: 2, ..begin };
            edit(&mut bad, slot, |p| p.controls = controls);
            let mut checkpoint = 0;
            let mut live = 1;
            assert_eq!(
                client.reconcile(
                    &mut checkpoint,
                    &mut live,
                    &[begin, bad],
                    |n, _| *n += 1,
                    |n| *n,
                ),
                Err(Error::Invalid)
            );
            assert_eq!(client, original);
            assert_eq!((checkpoint, live), (0, 1));
        }
    }
}

#[test]
fn unsupported_local_actions_do_not_spend_a_sequence_number() {
    let mut net = Prediction::new(Seats::Two, Player(0), 0, 1).unwrap();
    for invalid in [
        Controls {
            held: 2,
            ..movement(0)
        },
        Controls {
            pressed: 4,
            ..movement(0)
        },
    ] {
        assert_eq!(net.push(invalid), Err(Error::Invalid));
    }
    assert_eq!(
        net.push(Controls {
            held: 1,
            ..movement(30)
        })
        .unwrap()
        .sequence,
        1
    );
}

#[test]
fn seeded_extra_replay_work_exceeds_the_one_fork_limit() {
    use std::cell::Cell;
    assert_eq!(WINDOW, 32);
    for size in [5, 32] {
        let cost = |extra: bool| {
            let mut net = Prediction::new(Seats::Two, Player(0), 0, 1).unwrap();
            let mut frames = Vec::new();
            for tick in 1..=size {
                let sample = net.push(movement(32)).unwrap();
                if tick <= 3 {
                    frames.push(Frame {
                        tick,
                        players: pair([
                            sample,
                            Sample {
                                sequence: tick,
                                controls: movement(12),
                            },
                        ]),
                    });
                }
            }
            let steps = Cell::new(0);
            let forks = Cell::new(0);
            let mut state = 0;
            let mut live = size;
            let step = |n: &mut u32, _: Inputs| {
                steps.set(steps.get() + 1);
                *n += 1;
            };
            let replayed = net
                .reconcile(&mut state, &mut live, &frames, step, |n| {
                    forks.set(forks.get() + 1);
                    if extra {
                        let mut copy = *n;
                        step(&mut copy, Inputs::default());
                    }
                    *n
                })
                .unwrap();
            assert_eq!(replayed, Some(size as usize - 3));
            assert_eq!((state, live), (3, size));
            (forks.get(), steps.get())
        };
        assert_eq!(cost(false), (1, size));
        assert_ne!(cost(true), (1, size));
    }
}

#[test]
fn a_later_turn_never_changes_the_direction_of_a_tap() {
    let mut stream = Commands::default();
    for sequence in 1..=5 {
        let sample = Sample {
            sequence,
            controls: Controls {
                pressed: u32::from(sequence == 1),
                look: if sequence == 1 { [12, -7] } else { [800, 1] },
                ..movement(30)
            },
        };
        stream.receive(&data::encode(&sample), 1).unwrap();
    }
    let tap = stream.step();
    assert_eq!((tap.sequence, tap.controls.look), (1, [12, -7]));
    assert_eq!(tap.controls.pressed, 1);
    let turn = stream.step();
    assert_eq!((turn.sequence, turn.controls.look), (3, [1600, 2]));
    assert_eq!(turn.controls.pressed, 0);
}

#[test]
fn seeded_whole_room_reset_breaks_the_continuing_players_stream() {
    use exact_game_net::Room;
    for joining in [0, 1] {
        let slot = Player(joining);
        let other = Player(1 - joining);
        let resume = |reset_both| -> Result<(), Error> {
            let mut room = Room::new(Seats::Two, 40, 0);
            let mut staying = Prediction::new(Seats::Two, other, 40, 0)?;
            let mut leaving = Prediction::new(Seats::Two, slot, 40, 0)?;
            for i in 1..=3 {
                room.receive(other, &data::encode(&staying.push(movement(i))?))?;
                room.receive(slot, &data::encode(&leaving.push(movement(-i))?))?;
            }
            for _ in 0..2 {
                staying.confirm(room.step()?)?;
            }
            assert_eq!(room.tick(), 42);
            assert_eq!(room.reset(Player(2)), Err(Error::Invalid));
            if reset_both {
                room = Room::new(Seats::Two, room.tick(), 0);
            } else {
                room.reset(slot)?;
            }
            let mut back = Prediction::new(Seats::Two, slot, room.tick(), 0)?;
            let waiting = room.step()?;
            staying.confirm(waiting)?;
            back.confirm(waiting)?;
            assert_eq!(waiting.players[usize::from(other.0)].sequence, 3);
            assert_eq!(waiting.players[usize::from(slot.0)], Sample::default());
            let first = back.push(movement(9))?;
            let next = staying.push(movement(12))?;
            room.receive(slot, &data::encode(&first))?;
            room.receive(other, &data::encode(&next))?;
            let both = room.step()?;
            staying.confirm(both)?;
            back.confirm(both)?;
            assert_eq!(both.players[usize::from(slot.0)], first);
            assert_eq!(both.players[usize::from(other.0)], next);
            assert_eq!((first.sequence, next.sequence, room.tick()), (1, 4, 44));
            Ok(())
        };
        assert_eq!(resume(true), Err(Error::Sequence));
        assert_eq!(resume(false), Ok(()));
    }
}

#[test]
fn seeded_impossible_acknowledgments_cannot_commit_a_prefix() {
    let mut net = Prediction::new(Seats::Two, Player(0), 0, 1).unwrap();
    let tap = Controls {
        pressed: 1,
        look: [21, 10],
        ..movement(10)
    };
    let a = net.push(tap).unwrap();
    let b = net.push(tap).unwrap();
    let c = net.push(tap).unwrap();
    net.push(movement(10)).unwrap();
    net.push(movement(10)).unwrap();
    let saved = net;
    let first = Frame {
        tick: 1,
        players: pair([a, Sample::default()]),
    };
    for players in [
        [a, Sample::default()],
        [
            b,
            Sample {
                sequence: 0,
                controls: tap,
            },
        ],
        [
            Sample {
                controls: movement(0),
                ..b
            },
            Sample::default(),
        ],
        [c, Sample::default()],
    ] {
        let (mut confirmed, mut live) = (0, 5);
        let wrong = Frame {
            tick: 2,
            players: pair(players),
        };
        let result = net.reconcile(
            &mut confirmed,
            &mut live,
            &[first, wrong],
            |state, _| *state += 1,
            |s| *s,
        );
        assert_eq!(result, Err(Error::Sequence));
        assert_eq!((net, confirmed, live), (saved, 0, 5));
    }
    let invalid_start = Frame {
        players: pair([
            Sample {
                sequence: 0,
                controls: tap,
            },
            Sample::default(),
        ]),
        ..first
    };
    assert_eq!(net.confirm(invalid_start), Err(Error::Sequence));
    assert_eq!(net, saved);
    assert!(!net.confirm(first).unwrap());
    let hold = Frame {
        tick: 2,
        players: pair([
            Sample {
                controls: movement(10),
                ..a
            },
            Sample::default(),
        ]),
    };
    assert!(net.confirm(hold).unwrap());
}

#[test]
fn a_combined_ack_requires_both_trailing_samples_and_the_summed_look() {
    let mut net = Prediction::new(Seats::Two, Player(1), 12, 0).unwrap();
    let mut stream = Commands::default();
    for shift in [12, -8] {
        let s = net
            .push(Controls {
                look: [shift, 0],
                ..movement(12)
            })
            .unwrap();
        stream.receive(&data::encode(&s), 0).unwrap();
    }
    let mut frame = Frame {
        tick: 13,
        players: pair([
            Sample::default(),
            Sample {
                sequence: 2,
                controls: Controls {
                    look: [4, 0],
                    ..movement(12)
                },
            },
        ]),
    };
    assert_eq!(net.confirm(frame), Err(Error::Sequence));
    for _ in 0..2 {
        stream
            .receive(&data::encode(&net.push(movement(12)).unwrap()), 0)
            .unwrap();
    }
    assert_eq!(stream.step(), frame.players[1]);
    edit(&mut frame, 1, |p| p.controls.look = [3, 0]);
    assert_eq!(net.confirm(frame), Err(Error::Sequence));
    edit(&mut frame, 1, |p| p.controls.look = [4, 0]);
    assert!(net.confirm(frame).unwrap());
    assert_eq!(net.pending().len(), 2);
}

#[test]
fn a_repeated_ack_cannot_change_a_stick_or_extend_a_hold() {
    let mut net = Prediction::new(Seats::Two, Player(0), 0, 0).unwrap();
    let ack = net.push(movement(8)).unwrap();
    let mut frame = Frame {
        tick: 1,
        players: pair([ack, Sample::default()]),
    };
    net.confirm(frame).unwrap();
    frame.tick = 2;
    edit(&mut frame, 0, |p| p.controls = movement(7));
    assert_eq!(net.confirm(frame), Err(Error::Sequence));
    let mut restored: Prediction = data::decode(&data::encode(&net)).unwrap();
    edit(&mut frame, 0, |p| *p = ack);
    for tick in 2..=4 {
        frame.tick = tick;
        assert!(restored.confirm(frame).unwrap());
    }
    frame.tick = 5;
    assert_eq!(restored.confirm(frame), Err(Error::Sequence));
    edit(&mut frame, 0, |p| p.controls = Controls::default());
    assert!(restored.confirm(frame).unwrap());
}

#[test]
fn both_streams_keep_the_rooms_action_mask_after_replacement() {
    use exact_game_net::Room;
    let mut room = Room::new(Seats::Two, 8, 1);
    for slot in [Player(0), Player(1)] {
        for _ in 0..2 {
            let send = |room: &mut Room, held| {
                room.receive(
                    slot,
                    &data::encode(&Sample {
                        sequence: 1,
                        controls: Controls {
                            held,
                            ..Default::default()
                        },
                    }),
                )
            };
            assert_eq!(send(&mut room, 2), Err(Error::Invalid));
            send(&mut room, 1).unwrap();
            room.reset(slot).unwrap();
        }
    }
}

#[test]
fn seeded_wrong_width_or_last_seat_cannot_partially_commit_a_batch() {
    use exact_game_net::Room;
    for invalid in [0, 1, 5, usize::MAX] {
        assert_eq!(Seats::new(invalid), Err(Error::Invalid));
    }
    for n in 2..=4 {
        let seats = Seats::new(n).unwrap();
        let mut host = Room::new(seats, 0, 1);
        let outside = Player(n as u8);
        assert_eq!(Prediction::new(seats, outside, 0, 1), Err(Error::Invalid));
        assert_eq!(host.reset(outside), Err(Error::Invalid));
        let mut client = Prediction::new(seats, Player(0), 0, 1).unwrap();
        let mut frames = Vec::new();
        for i in 1..=2 {
            let bytes = data::encode(&client.push(movement(i)).unwrap());
            assert_eq!(host.receive(outside, &bytes), Err(Error::Invalid));
            host.receive(Player(0), &bytes).unwrap();
            frames.push(host.step().unwrap());
        }
        let saved = client;
        for resize in [true, false] {
            let mut bad = frames[1];
            let mut last = bad.players.pop().unwrap();
            if !resize {
                last.controls.movement[0] = -128;
                bad.players.push(last).unwrap();
            }
            let (mut confirmed, mut live) = (0, 2);
            assert_eq!(
                client.reconcile(
                    &mut confirmed,
                    &mut live,
                    &[frames[0], bad],
                    |_, _| panic!(),
                    |_| panic!()
                ),
                Err(Error::Invalid)
            );
            assert_eq!(client, saved);
        }
        assert_eq!(
            client.reconcile(&mut 0, &mut 2, &frames, |_, _| {}, |_| panic!()),
            Ok(None)
        );
    }
}

#[test]
fn every_seat_predicts_only_remote_levels_and_can_rejoin_alone() {
    use exact_game_net::Room;
    for n in 2..=4 {
        for rejoin in 0..n {
            let seats = Seats::new(n).unwrap();
            let mut room = Room::new(seats, 0, 15);
            let mut clients: Vec<_> = (0..n)
                .map(|i| Prediction::new(seats, Player(i as u8), 0, 15).unwrap())
                .collect();
            for tick in 1..=6 {
                if tick == 4 {
                    let slot = Player(rejoin as u8);
                    room.reset(slot).unwrap();
                    clients[rejoin] = Prediction::new(seats, slot, room.tick(), 15).unwrap();
                }
                for (i, net) in clients.iter_mut().enumerate() {
                    let controls = Controls {
                        held: 1 << i,
                        pressed: 1 << i,
                        look: [tick, i as i16],
                        ..movement(i as i8 + 1)
                    };
                    let input = net.push(controls).unwrap();
                    let predicted = net.latest().unwrap();
                    for (k, &c) in predicted.iter().enumerate() {
                        let expected = if i == k {
                            controls
                        } else if k >= n || tick == 1 || (i == rejoin && tick == 4) {
                            Controls::default()
                        } else {
                            Controls {
                                held: 1 << k,
                                ..movement(k as i8 + 1)
                            }
                        };
                        assert_eq!(c, expected);
                    }
                    room.receive(Player(i as u8), &data::encode(&input))
                        .unwrap();
                }
                let f = room.step().unwrap();
                let bytes = data::encode(&f);
                assert_eq!(bytes.len(), 8 + n * 18);
                assert_eq!(bytes.len(), seats.frame_bytes());
                assert_eq!(data::decode::<Frame>(&bytes).unwrap(), f);
                for (i, net) in clients.iter_mut().enumerate() {
                    assert_eq!(
                        f.players[i].sequence,
                        if i == rejoin && tick >= 4 {
                            tick as u32 - 3
                        } else {
                            tick as u32
                        }
                    );
                    let mut confirmed = [Controls::default(); 4];
                    let mut live = confirmed;
                    assert_eq!(
                        net.reconcile(
                            &mut confirmed,
                            &mut live,
                            &[f],
                            |s, input| *s = input,
                            |s| *s
                        ),
                        Ok(Some(0))
                    );
                    assert_eq!(confirmed, f.controls());
                    assert_eq!(live, confirmed);
                    *net = data::decode(&data::encode(net)).unwrap();
                }
            }
        }
    }
}
