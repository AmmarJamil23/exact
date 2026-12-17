use exact_core_plan::Links;
use exact_plan::Plan;
use std::collections::BTreeSet;

#[test]
fn indexed_release_bodies_match_lowering_and_refuse_foreign_wires() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/indexed.links.rs"));
    let plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/indexed.plan"))).unwrap();
    let mut wires = BTreeSet::new();
    plan.each_code(&mut |row| {
        if row.len > 0 {
            wires.insert(plan.code(row));
        }
    });
    assert!(wires.len() >= 320);
    let source = include_str!(concat!(env!("OUT_DIR"), "/indexed.links.rs"));
    assert!(source.contains("lower_selected"));
    assert!(!source.contains("exact_core_eval::Step"));
    let admits = LINKS.body.admits.unwrap();
    let refuse = |wire: &[u8]| {
        assert!(!admits(wire));
        assert_eq!(
            (LINKS.body.lower)(wire).err().as_deref(),
            Some("unlinked Contract body; regenerate the evaluator links")
        );
    };
    let mut foreign_operands = 0;
    let mut wide = 0;
    for wire in &wires {
        assert!(admits(wire));
        let steps = (LINKS.body.lower)(wire).unwrap();
        let expected = exact_core_eval::lower(wire).unwrap();
        assert_eq!(steps.len(), expected.len());
        for (step, want) in steps.iter().zip(expected) {
            assert_eq!(step.pc, want.pc);
            assert_eq!(step.operand, want.operand);
            assert!(std::ptr::fn_addr_eq(step.run, want.run));
        }
        if wire.len() > 2 {
            let mut foreign = wire.to_vec();
            foreign[1] ^= 1;
            if !wires.contains(foreign.as_slice()) && exact_core_eval::lower(&foreign).is_ok() {
                refuse(&foreign);
                foreign_operands += 1;
            }
        }
        if wire.len() > 16 {
            wide += 1;
            let mut changed = wire.to_vec();
            for i in 0..wire.len() {
                for bit in 0..8 {
                    changed[i] ^= 1 << bit;
                    if !wires.contains(changed.as_slice()) {
                        refuse(&changed);
                    }
                    changed[i] ^= 1 << bit;
                }
            }
        }
        let mut extended = wire.to_vec();
        extended.push(0);
        let mut changed = wire.to_vec();
        *changed.last_mut().unwrap() ^= 1;
        for other in [&wire[..wire.len() - 1], &extended, &changed] {
            if !wires.contains(other) {
                refuse(other);
            }
        }
    }
    assert!(foreign_operands >= 320);
    assert!(wide >= 8);
    refuse(&[]);
}

#[test]
fn indexed_release_bodies_share_long_prefixes_and_suffixes_without_aliasing() {
    use exact_core::vm::bodies;
    let mut wires = Vec::new();
    for n in 0..97u8 {
        let mut wire = vec![1; 256];
        wire.push(n);
        wire.extend(vec![2; 300]);
        wires.push(wire);
        // Two distant operands would force a contiguous literal to repeat 1 KiB.
        let mut spread = vec![4; 1024];
        spread[0] = n;
        spread[1023] = n;
        wires.push(spread);
    }
    // Include proper prefixes and lengths with a single body.
    wires.extend([vec![1; 256], vec![1; 512], vec![3; 1024]]);
    let set: BTreeSet<_> = wires.iter().map(Vec::as_slice).collect();
    let (directory, bytes) = bodies::encode(&set).unwrap();
    let total = bytes.len() + std::mem::size_of_val(directory.as_slice());
    assert!(total < wires.iter().map(Vec::len).sum::<usize>() / 8);
    for wire in &wires {
        assert!(bodies::contains(&directory, &bytes, wire));
        for i in [0, 255, wire.len() - 1] {
            let mut other = wire.clone();
            other[i] ^= 0x80;
            assert_eq!(
                bodies::contains(&directory, &bytes, &other),
                set.contains(other.as_slice())
            );
        }
    }
}
