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
    }
    // A proper prefix, a body entirely made of borrowed bytes and a wide literal.
    wires.extend([vec![1; 256], vec![1; 512], vec![3; 1024]]);
    let set: BTreeSet<_> = wires.iter().map(Vec::as_slice).collect();
    let (blocks, bytes) = bodies::encode(&set).unwrap();
    assert!(bytes.len() < wires.iter().map(Vec::len).sum::<usize>() / 4);
    for wire in &wires {
        assert!(bodies::contains(&blocks, &bytes, wire));
        for i in [0, 255, wire.len() - 1] {
            let mut other = wire.clone();
            other[i] ^= 0x80;
            assert_eq!(
                bodies::contains(&blocks, &bytes, &other),
                set.contains(other.as_slice())
            );
        }
    }
}
