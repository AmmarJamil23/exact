//! Stage 2 fills a call's omitted optional arguments the way the compiler does.

use contract_validate::{validate_plan, BodyVerdict};
use std::path::Path;

#[test]
fn a_call_that_omits_an_optional_argument_matches_the_compiled_action() {
    let src = r#"component App:
  state count = 0
  state history: number[32] = []
  action add(n: number):
    let next = count + n
    count = next
    history = history.concat([next]).slice(-31)
  view:
    column(gap=8):
      text(`${count}`)
      button("Add one", press=add(1))
"#;
    let plan = contract::compile(src).unwrap();
    let file = contract_syntax::parse(src).unwrap();
    let expanded = contract_syntax::expand(&file).unwrap();
    let report = validate_plan(&file, &expanded, &plan);
    assert_eq!(report.verdicts.len(), 1, "{report:?}");
    report.require_all_validated().unwrap();

    let shorter = contract::compile(&src.replace("slice(-31)", "slice(-31, 1)")).unwrap();
    let report = validate_plan(&file, &expanded, &shorter);
    assert!(
        matches!(&report.verdicts[..], [BodyVerdict::Mismatch { body, .. }] if body == "action add"),
        "{report:?}"
    );
}

#[test]
fn number_formatting_takes_the_locale_after_the_optional_argument() {
    let src = r#"component Totals:
  state count = 17
  derive grouped = formatNumber(count, "decimal")
  derive cents = formatNumber(count, "decimal", 2)
  view:
    column:
      text grouped
      text cents
"#;
    let file = contract_syntax::parse(src).unwrap();
    let expanded = contract_syntax::expand(&file).unwrap();
    let plain = contract::compile(src).unwrap();
    let localized =
        contract::compile_path_source(Path::new("tests/localized/app.contract"), src).unwrap();
    assert!(plain.format.is_none() && localized.format.is_some());
    for plan in [&plain, &localized] {
        let report = validate_plan(&file, &expanded, plan);
        assert_eq!(report.verdicts.len(), 2, "{report:?}");
        report.require_all_validated().unwrap();
    }
}
