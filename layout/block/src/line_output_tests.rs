use super::*;

/// A call that publishes lines hashes 512 parts of a shifted line at most, and
/// gathers one chunk of them, whether it is offered a unit or every unit.
#[test]
fn a_call_publishes_a_bounded_part_whatever_its_budget() {
    let calls = |lines: usize, parts: usize, units: u32| {
        let arena = FragmentArena::default();
        let mut pending = Pending::default();
        for _ in 0..lines {
            let range = LineTextRange {
                character: ' ',
                source: 0..1,
                position: LayoutPoint::default(),
                width: U::ZERO,
            };
            pending.push(LineRecord {
                text_ranges: vec![range; parts],
                ..Default::default()
            });
        }
        assert!(pending.shift_one(&mut 0, &mut 0, U::ZERO));
        let mut publish = || pending.publish(&arena, &mut Budget::new(units)).is_none();
        (1..).take_while(|_| publish()).count() + 1
    };
    for units in [1, u32::MAX] {
        assert!(calls(1, 4_096, units) >= 4_096 / 512, "a shifted line");
        assert!(calls(1_024, 0, units) >= 4, "four chunks");
    }
}
