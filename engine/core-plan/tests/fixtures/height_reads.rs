use super::HeightReads;

#[test]
fn a_short_budget_never_caches_a_partial_writer_index() {
    let plan = contract::compile(
        r#"component App:
  state height = "20px" persist
  action small:
    height = "space.sm"
  action large:
    height = "space.md"
  view:
    text "A" line-height=height
"#,
    )
    .unwrap();
    let mut reads = HeightReads {
        remaining: 2, // One action and its write.
        ..HeightReads::default()
    };
    assert!(reads.writers(&plan, 0).is_none());

    // Rebuild from both actions, then charge each body even on a cache hit.
    reads.remaining = 6;
    let bodies = reads.writers(&plan, 0).unwrap();
    assert_eq!(
        bodies.as_slice(),
        &[plan.actions[0].body, plan.actions[1].body]
    );
    assert_eq!(reads.remaining, 0);
    assert!(reads.writers(&plan, 0).is_none());
}

#[test]
fn closed_height_writers_materialize_each_literal_once() {
    use std::fmt::Write;
    let tall = format!("{}24px", " ".repeat(4096));
    let mut source = String::from(
        r#"component App:
  state height = "20px"
  state note = ""
  state count = 0
"#,
    );
    // Shared bodies and distinct bodies can both refer to one long literal.
    for i in 0..16 {
        writeln!(
            source,
            "  action set{i}:\n    count = {}\n    note = \"{tall}\"\n    height = \"{tall}\"",
            i % 4
        )
        .unwrap();
    }
    source.push_str(
        r#"  action reset:
    height = "20px"
  action larger:
    height = "28px"
  view:
    text "A" line-height=height
"#,
    );
    let plan = contract::compile(&source).unwrap();
    assert_eq!(plan.actions[0].body, plan.actions[4].body);
    assert_ne!(plan.actions[0].body, plan.actions[1].body);
    let binding = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == crate::vocab::StyleId::LineHeight as u16
        })
        .unwrap();
    let mut result = (Vec::new(), false);
    let (_, bytes) = crate::state::work_tests::allocation_work(|| {
        result = crate::LineHeights::known(&plan, &binding);
    });
    let (values, closed) = result;
    assert!(closed);
    assert_eq!(values.len(), 3);
    assert_eq!(
        values,
        ["20px", tall.as_str(), "28px"].map(exact_plan::Value::str)
    );
    assert!(bytes < 2 * tall.len(), "allocated {bytes} bytes");
}

#[test]
fn shared_write_ranges_retain_closed_calculated_heights() {
    use std::fmt::Write;
    let mut source = String::from("component App:\n  state height = \"20px\"\n");
    for i in 0..15 {
        writeln!(source, "  state width{i} = 0").unwrap();
    }
    source.push_str("  action grow:\n");
    for i in 0..15 {
        writeln!(source, "    width{i} = 1").unwrap();
    }
    source.push_str(
        r#"    height = "calc(3rem + 2px)"
  view:
    text "A" line-height=height
"#,
    );
    let mut plan = contract::compile(&source).unwrap();
    let row = plan.actions[0].clone();
    assert_eq!(row.writes.len, 16);
    for _ in 1..512 {
        plan.actions.push(row.clone());
    }
    let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let binding = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == crate::vocab::StyleId::LineHeight as u16
        })
        .unwrap();
    let (values, closed) = crate::LineHeights::known(&plan, &binding);
    assert_eq!(
        values,
        ["20px", "calc(3rem + 2px)"].map(exact_plan::Value::str)
    );
    assert!(closed);

    // A second entry point can reuse the suffix after the first numeric store.
    let mut overlap = plan;
    let body = &mut overlap.actions[511].body;
    body.offset += 14;
    body.len -= 14;
    let overlap = exact_plan::Plan::decode(&overlap.encode()).unwrap();
    let (choices, closed) = crate::LineHeights::known(&overlap, &binding);
    assert!(
        choices.contains(&exact_plan::Value::str("calc(3rem + 2px)")),
        "{choices:?}"
    );
    assert!(!closed);
}

#[test]
fn action_only_fragments_supply_both_height_choices_after_mount() {
    for (fragment, expr) in [
        ("space.", r#"part + (tall ? "md" : "sm")"#),
        ("px", r#"(tall ? "26" : "16") + part"#),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state piece: string? = none
  state tall = false
  action choose:
    piece = some("{fragment}")
  action chooseAndToggle:
    piece = some("{fragment}")
    tall = !tall
  view:
    text "A" line-height=(match piece {{ case some(part) => {expr}, case none => "20px" }})
"#
        ))
        .unwrap();
        let binding = plan
            .bindings
            .iter()
            .find(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && b.id == crate::vocab::StyleId::LineHeight as u16
            })
            .unwrap();
        let (choices, closed) = crate::LineHeights::collect(&plan, &binding);
        assert!(!closed);
        assert!(choices.contains(&(exact_plan::Value::str("20px"), true)));
        let expected = if fragment == "px" {
            ["26px", "16px"]
        } else {
            ["space.md", "space.sm"]
        };
        for value in expected {
            assert!(
                choices.contains(&(exact_plan::Value::str(value), false)),
                "{expr}: {choices:?}"
            );
        }
        assert_eq!(choices.len(), 3);
    }
}
