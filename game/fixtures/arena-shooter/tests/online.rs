use exact_game_arena_shooter::{online, Fighter};
use exact_game_core::{data, Player, Sim};
use exact_game_net::{Controls, Prediction, Room};

fn fighter(sim: &Sim, slot: u8) -> Fighter {
    *sim.world()
        .query::<&Fighter>()
        .iter()
        .find(|(_, f)| f.slot == slot)
        .unwrap()
        .1
}

#[test]
fn each_seat_turns_only_its_own_fighter() {
    let mut a = online::start(21);
    let mut b = online::start(21);
    let turn = Controls {
        look: [16384, 0],
        ..Default::default()
    };
    let before = [fighter(&a, 1).yaw, fighter(&a, 2).yaw];
    online::step(&mut a, [turn, Controls::default()]);
    online::step(&mut b, [Controls::default(), turn]);
    assert_eq!(fighter(&a, 2).yaw, before[1]);
    assert_eq!(fighter(&b, 1).yaw, before[0]);
    assert!(fighter(&a, 1).yaw < before[0]);
    assert!(fighter(&b, 2).yaw < before[1]);
}

#[test]
fn two_machines_confirm_one_duel_across_delayed_input_and_bursts() {
    let mut room = Room::default();
    let mut host = online::start(840);
    let mut clients = [0, 1].map(|i| {
        (
            Prediction::new(Player(i), 0, online::ACTIONS).unwrap(),
            online::start(840),
            online::start(840),
        )
    });
    let mut waiting = Vec::new();
    let mut packets = Vec::new();
    let mut corrections = 0;
    for t in 0..246 {
        if t < 240 {
            let mut pair = Vec::new();
            for (i, (net, _, live)) in clients.iter_mut().enumerate() {
                let controls = Controls {
                    movement: [if t < 90 { 56 } else { -82 }, 92],
                    look: [if i == 0 { 4000 } else { -6000 }, 0],
                    pressed: u32::from(t == 22 + i),
                    ..Default::default()
                };
                pair.push(data::encode(&net.push(controls).unwrap()));
                online::step(live, net.latest().unwrap());
            }
            packets.push(pair);
        }
        if t >= 6 {
            for (slot, bytes) in packets[t - 6].iter().enumerate() {
                room.receive(Player(slot as u8), bytes, online::ACTIONS)
                    .unwrap();
            }
        }
        let frame = room.step().unwrap();
        online::step(&mut host, frame.players.map(|p| p.controls));
        waiting.push(frame);
        if t % 5 == 4 || t == 245 {
            for (net, confirmed, live) in &mut clients {
                let work = net
                    .reconcile(confirmed, live, &waiting, online::step, |s| {
                        s.checkpoint().open()
                    })
                    .unwrap();
                corrections += usize::from(work.is_some());
                assert_eq!(confirmed.hash(), host.hash());
                let mut expected = host.checkpoint().open();
                for pair in net.pending() {
                    online::step(&mut expected, pair);
                }
                assert_eq!(live.hash(), expected.hash());
            }
            waiting.clear();
        }
    }
    assert!(corrections > 0);
    for (net, _, live) in clients {
        assert_eq!(net.pending().len(), 0);
        assert_eq!(live.hash(), host.hash());
    }
}

#[test]
fn a_claim_replays_both_human_seats_from_seed_and_arguments() {
    use exact_game_arena_shooter::{ArenaShooter, IDENTITY};
    use exact_game_core::{InputEvent, InputKind};
    use exact_game_replay::{Policy, Recorder, Replay, POLICY_HASH_EVERY};
    let mut sim = online::start(840);
    let mut recorder =
        Recorder::under(&sim, Policy::claim::<ArenaShooter>(Some("paused"))).unwrap();
    for tick in 0..POLICY_HASH_EVERY {
        if tick == 8 {
            let at = sim.tick();
            recorder
                .input(
                    &mut sim,
                    InputEvent {
                        at,
                        player: Player(1),
                        kind: InputKind::Axis("move".into(), [0., 1.]),
                    },
                )
                .unwrap();
        }
        recorder.before(&mut sim).unwrap();
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    let tape = recorder.finish().unwrap();
    let mut replay = Replay::open::<ArenaShooter>(&tape, IDENTITY).unwrap();
    replay.step_to(sim.tick()).unwrap();
    assert_eq!(replay.sim().hash(), sim.hash());
}

#[test]
fn seeded_missing_movement_or_jump_fails_the_second_seat_drive() {
    let jumps = |movement, pressed| {
        let mut sim = online::start(41);
        sim.step(12);
        online::step(
            &mut sim,
            [
                Controls::default(),
                Controls {
                    movement,
                    pressed,
                    ..Default::default()
                },
            ],
        );
        let first = fighter(&sim, 1);
        let second = fighter(&sim, 2);
        first.grounded
            && first.planar.length() == 0.
            && second.planar.length() > 0.
            && second.vertical > 7.
    };
    assert!(jumps([0, 127], 1));
    assert!(!jumps([0, 0], 1));
    assert!(!jumps([0, 127], 0));
}

#[test]
fn sprint_and_aim_taps_between_ticks_leave_no_button_edges() {
    let mut sim = online::start(14);
    let tap = Controls {
        pressed: (1 << 2) | (1 << 3),
        ..Default::default()
    };
    let _record = sim.record_inputs();
    let start = sim.input_cursor();
    online::step(&mut sim, [Controls::default(), tap]);
    let events = sim.inputs_queued(start).unwrap();
    assert!(!events.is_empty());
    assert!(!events
        .iter()
        .any(|(_, e)| matches!(e.kind, exact_game_core::InputKind::Pressed(_))));
    #[cfg(debug_assertions)]
    assert!(!sim
        .warnings()
        .iter()
        .any(|w| w.kind == exact_game_core::WarningKind::HeldOnly));
}
