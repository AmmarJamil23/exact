use exact_game_arena_shooter::online;
use exact_game_core::{data, Player};
use exact_game_net::{Controls, Inputs, Prediction, Room, Seats};

fn step(sim: &mut exact_game_core::Sim, [a, b, ..]: Inputs) {
    online::step(sim, [a, b]);
}

pub fn drive() -> u64 {
    let mut room = Room::new(Seats::Two, 0, online::ACTIONS);
    let mut host = online::start(840);
    let mut clients = [0, 1].map(|i| {
        (
            Prediction::new(Seats::Two, Player(i), 0, online::ACTIONS).unwrap(),
            online::start(840),
            online::start(840),
        )
    });
    let mut waiting = Vec::new();
    let mut packets = Vec::new();
    let mut corrections = 0;
    let mut matches = 0;
    let mut delivered = 0;
    let mut ack = 0;
    let mut combined = 0;
    for t in 0..248 {
        if t < 240 {
            let mut pair = Vec::new();
            for (i, (net, _, live)) in clients.iter_mut().enumerate() {
                let controls = Controls {
                    movement: [if t < 90 { 56 } else { -82 }, 92],
                    look: [
                        if t >= 144 {
                            0
                        } else if i == 0 {
                            4000
                        } else {
                            -6000
                        },
                        0,
                    ],
                    pressed: u32::from(t == 22 + i),
                    ..Default::default()
                };
                pair.push(data::encode(&net.push(controls).unwrap()));
                step(live, net.latest().unwrap());
            }
            packets.push(pair);
        }
        // Six ticks in transit. Release eight at a time during the burst segment.
        if t >= 6 && (!(60..140).contains(&t) || (t - 60) % 8 == 7) {
            while delivered < packets.len() && delivered <= t - 6 {
                for (slot, bytes) in packets[delivered].iter().enumerate() {
                    room.receive(Player(slot as u8), bytes).unwrap();
                }
                delivered += 1;
            }
        }
        let frame = room.step().unwrap();
        combined += usize::from(frame.players[0].sequence > ack + 1);
        ack = frame.players[0].sequence;
        step(&mut host, frame.controls());
        waiting.push(frame);
        if t % 5 == 4 || t == 247 {
            for (net, confirmed, live) in &mut clients {
                let work = net
                    .reconcile(confirmed, live, &waiting, step, |s| s.checkpoint().open())
                    .unwrap();
                corrections += usize::from(work.is_some());
                matches += usize::from(work.is_none());
                assert_eq!(confirmed.hash(), host.hash());
                let mut expected = host.checkpoint().open();
                for pair in net.pending() {
                    step(&mut expected, pair);
                }
                assert_eq!(live.hash(), expected.hash());
            }
            waiting.clear();
        }
    }
    assert!(
        corrections > 0 && matches > 0 && combined > 0,
        "corrections {corrections}, predictions {matches}, combined inputs {combined}"
    );
    for (net, _, live) in clients {
        assert_eq!(net.pending().len(), 0);
        assert_eq!(live.hash(), host.hash());
    }
    host.hash()
}
