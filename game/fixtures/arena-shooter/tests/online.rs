use exact_game_arena_shooter::{online, Fighter};
use exact_game_core::{data, Player, Sim};
use exact_game_net::{Controls, Prediction, Room};

fn yaw(sim: &Sim, slot: u8) -> f32 {
    sim.world()
        .query::<&Fighter>()
        .iter()
        .find(|(_, f)| f.slot == slot)
        .unwrap()
        .1
        .yaw
}

#[test]
fn seeded_swapped_slots_turn_the_wrong_fighter() {
    let mut a = online::start(21);
    let mut b = online::start(21);
    let turn = Controls {
        look: [16384, 0],
        ..Default::default()
    };
    let before = [yaw(&a, 1), yaw(&a, 2)];
    online::step(&mut a, [turn, Controls::default()]);
    online::step(&mut b, [Controls::default(), turn]);
    assert_eq!(yaw(&a, 2), before[1]);
    assert_eq!(yaw(&b, 1), before[0]);
    assert!(yaw(&a, 1) < before[0]);
    assert!(yaw(&b, 2) < before[1]);
}

#[test]
fn two_machines_confirm_one_duel_across_delayed_input_and_bursts() {
    let mut room = Room::default();
    let mut host = online::start(840);
    let mut clients = [0, 1].map(|i| {
        (
            Prediction::new(Player(i), 0).unwrap(),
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
