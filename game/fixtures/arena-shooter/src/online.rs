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

/// Sprint and aim use their held state. Fire accepts a hold or a tap.
/// Jump, slide, reload and equipment changes use presses.
pub fn step(sim: &mut Sim, pair: [Controls; 2]) {
    let at = sim.tick();
    let previous = sim.holding();
    for (i, controls) in pair.into_iter().enumerate() {
        let player = Player(i as u8);
        let held = previous
            .iter()
            .filter(|e| e.player == player)
            .map(|e| &e.kind);
        let mut apply = |kind| {
            sim.input(InputEvent { at, player, kind })
                .expect("current arena tick");
        };
        for (name, value) in [
            ("move", controls.movement.map(|v| f32::from(v) / 127.)),
            ("look", controls.look.map(|v| f32::from(v) / 32768.)),
        ] {
            let before = held
                .clone()
                .find_map(|kind| match kind {
                    InputKind::Axis(axis, v) if axis == name => Some(*v),
                    _ => None,
                })
                .unwrap_or_default();
            if value != before {
                apply(InputKind::Axis(name.into(), value));
            }
        }
        for (bit, &name) in BUTTONS.iter().enumerate() {
            let mask = 1 << bit;
            let continuous = matches!(name, "sprint" | "aim");
            let down = (continuous || name == "fire") && controls.held & mask != 0;
            let tap = !continuous && controls.pressed & mask != 0;
            let was_down = held
                .clone()
                .any(|kind| matches!(kind, InputKind::Pressed(a) if a == name));
            if tap || down && !was_down {
                apply(InputKind::Pressed(name.into()));
            }
            if !down && (was_down || tap) {
                apply(InputKind::Released(name.into()));
            }
        }
    }
    sim.step(1);
}
