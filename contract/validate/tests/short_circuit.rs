//! Stage 2 lowers `&&` and `||` to the conditionals the compiler emits.

use contract_validate::{validate_plan, BodyVerdict, PlanValidationReport};

fn validate(src: &str, plan: &exact_plan::Plan) -> PlanValidationReport {
    let file = contract_syntax::parse(src).unwrap();
    let expanded = contract_syntax::expand(&file).unwrap();
    validate_plan(&file, &expanded, plan)
}

#[test]
fn short_circuit_operators_match_the_compiled_derives() {
    let src = r#"component App:
  state text = ""
  state amount = 0
  derive both = text != "" && amount < 0
  derive either = text == "" || amount > 0
  derive error = text != "" && amount < 0 ? "Enter an amount, like 42.50." : ""
  derive repeated = both || both
  derive message = false && either ? "yes" : "no"
  view:
    column:
      text(error)
      text(`${both} ${either} ${repeated} ${message}`)
"#;
    let plan = contract::compile(src).unwrap();
    let report = validate(src, &plan);
    assert_eq!(report.verdicts.len(), 5, "{report:?}");
    report.require_all_validated().unwrap();
}

#[test]
fn a_let_binds_the_result_after_both_branches_drop_the_temporary() {
    let src = r#"component App:
  state saved = false
  action save(a: bool, b: bool, c: bool):
    let result = a && b || c
    saved = result
  view:
    text `${saved}`
"#;
    let plan = contract::compile(src).unwrap();
    let left_only = validate(&src.replace("a && b || c", "a"), &plan);
    assert!(
        matches!(&left_only.verdicts[..], [BodyVerdict::Mismatch { body, .. }] if body == "action save"),
        "{left_only:?}"
    );
    let report = validate(src, &plan);
    assert_eq!(report.verdicts.len(), 1, "{report:?}");
    report.require_all_validated().unwrap();
}
