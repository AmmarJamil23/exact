//! The two human seats of a 120 Hz duel. Use a fresh [exact_game_net::Room]
//! per match and pass the same frames to both clients.
use super::*;
use exact_game_net::Controls;

const BUTTONS: [&str; 11] = [
    "jump", "slide", "sprint", "aim", "fire", "reload", "next", "previous", "rifle", "rocket",
    "knife",
];
pub const ACTIONS: u32 = (1 << BUTTONS.len()) - 1;

pub fn start(seed: u64) -> Sim {
    Sim::new::<ArenaShooter>(Mode::TwoPlayers.into(), seed, IDENTITY).expect("arena setup")
}

/// Sprint, aim and fire use their held state. Jump, slide, reload and
/// equipment changes use presses. Both players act before movement.
pub fn step(sim: &mut Sim, pair: [Controls; 2]) {
    let at = sim.tick();
    for (i, controls) in pair.into_iter().enumerate() {
        let mut apply = |kind| {
            sim.input(InputEvent {
                at,
                player: Player(i as u8),
                kind,
            })
            .expect("current arena tick");
        };
        apply(InputKind::Axis(
            "move".into(),
            controls.movement.map(|v| f32::from(v) / 127.),
        ));
        apply(InputKind::Axis(
            "look".into(),
            controls.look.map(|v| f32::from(v) / 32768.),
        ));
        for (bit, name) in BUTTONS.iter().enumerate() {
            let mask = 1 << bit;
            let held = controls.held & mask != 0;
            let level = matches!(*name, "sprint" | "aim" | "fire");
            let tap = controls.pressed & mask != 0;
            if tap || level && held {
                apply(InputKind::Pressed((*name).into()));
            }
            if level && !held || !level && tap {
                apply(InputKind::Released((*name).into()));
            }
        }
    }
    sim.step(1);
}
