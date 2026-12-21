use crate::expr_tests::{build, days::BUILD_ROUTE, engine};

// Halves on both sides of zero, where rounding rules differ, before and after
// the press.
pub(crate) const MATH_BUTTON: &str = r#"fn price(cents: number) -> string:
  let dollars = floor(cents / 100)
  let rest = cents % 100
  `$${dollars}.${rest < 10 ? "0" : ""}${rest}`

component App:
  state cents = 1250
  action spend:
    cents = cents - 1500
  view:
    column:
      text price(cents) testId="price"
      text `${ceil(cents / 100)} ${round(cents / 100)} ${round(-cents / 100)}` testId="rounded"
      text `${max(cents, 0)} ${min(cents, 0)}` testId="bounds"
      button "Spend" press=spend testId="run"
"#;

#[test]
fn live_number_math_publishes_with_the_runners_labels() {
    let ids = ["price", "rounded", "bounds"].map(String::from);
    for route in ["", BUILD_ROUTE] {
        let source = format!("{route}{MATH_BUTTON}");
        let html = build(&source).unwrap_or_else(|e| panic!("{e}\n{source}"));
        let labels = engine(&source, &ids);
        assert_eq!(labels["price"], "$12.50");
        assert_eq!(labels["rounded"], "13 13 -12");
        for id in &ids {
            assert!(html.contains(&format!(">{}<", labels[id])), "{id}: {html}");
        }
        for call in [
            "Math.floor(",
            "Math.ceil(",
            "Math.round(",
            "Math.max(",
            "Math.min(",
        ] {
            assert!(html.contains(call), "{call} missing for {source}");
        }
    }
}

#[test]
fn seeded_live_sine_is_still_refused() {
    let source = MATH_BUTTON.replace("ceil(cents / 100)", "sin(cents / 100)");
    let error = build(&source).unwrap_err();
    assert!(error.contains("Call lowering (Sin)"), "{error}");
}
