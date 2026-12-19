use super::*;

#[test]
fn end_scope_and_reconcile_reject_incomplete_records() {
    let mut s = CoreSession::new(1);
    let a = s.derive(Expr::Read(CellId(20))).unwrap();
    s.turn(|t| {
        let s = &mut t.session;
        s.attach(a, RootKind::IntoView)?;
        let c = s.evaluation.candidates.first_mut().unwrap();
        c.scoped[1] = 0;
        c.verified = s.evaluation.revision;
        assert_eq!(s.end_scope(0), Err(CoreFault::InvalidPlan));
        assert_eq!(
            s.evaluation
                .reconcile(&mut s.demand, &mut s.scratch.journal),
            Err(CoreFault::InvalidPlan)
        );
        Err::<(), _>(CoreFault::DivByZero)
    })
    .unwrap_err();
}

#[test]
fn cell_and_allocator_rejournal_after_a_nested_watermark() {
    let mut s = CoreSession::new(1);
    let a = s.source(DemandValue::Int(0)).unwrap();
    s.scratch.journal.begin(DedupStamp(1));
    s.demand.edit(a, &mut s.scratch.journal).unwrap().source = Some(DemandValue::Int(1));
    let outer = s.arena.allocate(&mut s.scratch.journal).unwrap();
    for _ in 0..2 {
        let mark = s.scratch.mark();
        s.demand.edit(a, &mut s.scratch.journal).unwrap().source = Some(DemandValue::Int(2));
        s.arena.recycle(outer, &mut s.scratch.journal).unwrap();
        let next = s.arena.allocate(&mut s.scratch.journal).unwrap();
        assert_ne!(outer, next);
        let mut journal = core::mem::take(&mut s.scratch.journal);
        journal.replay(mark.records, &mut s).unwrap();
        s.scratch.journal = journal;
        s.scratch.reset(mark);
        assert_eq!(
            s.demand.get(a).unwrap().state.source,
            Some(DemandValue::Int(1))
        );
        assert!(s.arena.contains(outer));
        assert!(!s.arena.contains(next));
    }
    let mut journal = core::mem::take(&mut s.scratch.journal);
    journal.replay(0, &mut s).unwrap();
    assert_eq!(
        s.demand.get(a).unwrap().state.source,
        Some(DemandValue::Int(0))
    );
    assert!(!s.arena.contains(outer));
}

#[test]
fn second_merge_refusal_preserves_suffix_phase_and_revision() {
    let mut s = CoreSession::new(1);
    let a = s.source(DemandValue::Int(0)).unwrap();
    let b = s.source(DemandValue::Bool(false)).unwrap();
    s.turn(|t| {
        t.write_cell(a, DemandValue::Int(1))?;
        let s = &mut t.session;
        let old = s.evaluation.revision;
        s.evaluation.overlay.0.push((b, DemandValue::Int(2)));
        assert_eq!(s.merge_overlay(), Err(CoreFault::TypeMismatch));
        assert_eq!(s.evaluation.phase, TurnPhase::ActionSnapshot);
        assert_eq!(s.evaluation.revision, old);
        assert_eq!(s.evaluation.overlay.0, [(b, DemandValue::Int(2))]);
        s.evaluation.overlay.0[0].1 = DemandValue::Bool(true);
        s.merge_overlay()?;
        assert_eq!(s.check_write(a, DemandValue::Int(0))?, DemandValue::Int(1));
        Err::<(), _>(CoreFault::DivByZero)
    })
    .unwrap_err();
    assert_eq!(s.committed(a).unwrap().value, DemandValue::Int(0));
    assert_eq!(s.committed(b).unwrap().value, DemandValue::Bool(false));
}
