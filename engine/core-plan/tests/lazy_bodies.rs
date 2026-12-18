//! Bodies lowered on first use are refused at boot exactly as when lowered eagerly.
use exact_plan::{EventKind, Plan, SlotsId, Value};

const SOURCE: &str = r#"component App
  state count = 0
  action add(n: number)
    count = count + n
  action never()
    count = 100
  view
    column
      button press=add(2) testId="go"
        text "go"
"#;

fn boot(p: &Plan) -> Result<exact_core_plan::Session, String> {
    exact_core_link::boot(p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
}

/// `p` with `code` replaced by a body that jumps backward. Admission refuses it before any
/// action runs; `tests/bodies.rs` in `exact-core-regions` covers what only lowering refuses.
fn malformed(mut p: Plan, code: impl FnOnce(&mut Plan) -> &mut exact_plan::Code) -> Plan {
    let offset = p.code.len() as u32;
    use exact_plan::Opcode::{Jump, Return, Unit};
    p.code
        .to_mut()
        .extend([Unit as u8, Jump as u8, 0, 0, 0, 0, Return as u8]);
    *code(&mut p) = exact_plan::Code { offset, len: 7 };
    p
}

#[test]
fn a_malformed_action_or_argument_that_never_runs_still_refuses_boot() {
    let plan = contract::compile(SOURCE).unwrap();
    assert!(boot(&plan).is_ok());
    let never = plan
        .actions
        .iter()
        .position(|a| plan.str(a.name) == "never")
        .unwrap();
    let p = malformed(plan.clone(), |p| &mut p.actions.to_mut()[never].body);
    assert!(boot(&p).err().unwrap().contains("BadJump"));
    let p = malformed(plan, |p| &mut p.args.to_mut()[0].expr);
    assert!(boot(&p).err().unwrap().contains("BadJump"));
}

#[test]
fn a_lazily_lowered_argument_and_action_give_the_same_result_each_run() {
    let plan = contract::compile(SOURCE).unwrap();
    let mut s = boot(&plan).unwrap();
    let go = s.target("go").unwrap();
    for n in 1..=3 {
        s.dispatch(go, EventKind::Press, None).unwrap();
        assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(2. * f64::from(n))));
    }
}
