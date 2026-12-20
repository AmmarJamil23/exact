//! Refusal effects of the runner's standard calls, over admitted arguments
//! and linked capabilities. The plan roster supplies the exhaustive domain.

use exact_core_eval::{lower, run_with_locals, Trap};
use exact_plan::bytecode::{stdlib_checks_string_extent, stdlib_list_stepped};
use exact_plan::{asm::Asm, Plan, Stdlib, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallCheck {
    Total,
    Refuses,
    ListWork,
    StringExtent,
}

pub(crate) const fn check(function: Stdlib) -> CallCheck {
    use CallCheck::*;
    use Stdlib::*;
    if stdlib_checks_string_extent(function) {
        return StringExtent;
    }
    if stdlib_list_stepped(function) {
        return match function {
            Slice | Includes | IndexOf => ListWork,
            _ => Refuses,
        };
    }
    match function {
        SortBy | ToFixed | FormatNumber | FormatDecimal | Map | Filter | Frame | RangeFrame
        | Measure | ElementFromPoint | ElementsFromPoint | QuerySelectorAll => Refuses,
        // Route verbs return the previous value and report a declined move
        // through the router, separately from the expression evaluator.
        Open | Push | Replace | Back | Select | Go | Reset | SharedFiles | PerformanceNow
        | FormatTime | Length | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth
        | Params | SearchParam | Trim | First | At | FormatDate | StartsWith | EndsWith
        | ParseNumber | Ceil | Round | CalendarDiff | FormatDay | Sin | Cos | Fragment => Total,
        // Handled by `stdlib_checks_string_extent` / `stdlib_list_stepped` above.
        Join | Concat | Flat | Sum | Split | Range | Slice | Includes | IndexOf
        | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T => {
            unreachable!()
        }
    }
}

pub(crate) fn can_refuse(function: Stdlib) -> bool {
    check(function) != CallCheck::Total
}

pub(super) fn evaluate(plan: &Plan, f: Stdlib, args: &[Value]) -> Option<Result<Value, Trap>> {
    let mut code = Asm::new();
    for i in 0..f.arity() {
        code.load_local(i as u16);
    }
    code.call(f);
    let steps = lower(&code.finish()).ok()?;
    let mut scope = crate::bindings::ConstantScope::default();
    Some(run_with_locals(&steps, plan, &mut scope, args))
}

#[test]
fn runner_refusals_are_ordered_standard_calls() {
    let plan = exact_plan::builder::PlanBuilder::new(exact_kernel_style::SCHEMA_DIGEST, 1)
        .finish()
        .unwrap();
    const MAX_LIST_STEPS: usize = 65_536;
    let large = MAX_LIST_STEPS + 1;
    let number = Value::Number(1.);
    let numbers = Value::list(vec![number.clone(); large]);
    let words = Value::list(vec![Value::str("a"); large]);
    let nested = Value::list(vec![numbers.clone()]);
    let text = Value::str(&"a".repeat(large));
    let variants = [&numbers, &words, &nested];
    let mut refuses = Vec::new();
    for function in Stdlib::ALL {
        for (variant, list) in variants.into_iter().enumerate() {
            let mut args = function
                .params()
                .iter()
                .enumerate()
                .map(|(i, ty)| match *ty {
                    "any" | "list<number>" if i == 0 => list.clone(),
                    "any" if variant == 0 => Value::list(Vec::new()),
                    "any" => Value::str("missing"),
                    "number" => Value::Number(if i == 1 { 0. } else { large as f64 }),
                    "string" if i == 0 && variant == 0 => Value::str(""),
                    "string" if i == 0 => text.clone(),
                    _ => Value::str(""),
                })
                .collect::<Vec<_>>();
            if function.localized() {
                args.push(Value::str(""));
            }
            if matches!(evaluate(&plan, function, &args), Some(Err(error)) if !matches!(error, Trap::TypeMismatch { .. } | Trap::MissingCapability { .. }))
            {
                refuses.push(function);
                break;
            }
        }
    }
    assert!(refuses.len() >= 8);
    assert!(refuses.iter().copied().all(can_refuse), "{refuses:?}");
    assert!(refuses.contains(&Stdlib::EncodeRouteSegment));
}
