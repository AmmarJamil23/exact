use super::*;

#[test]
fn inspection_keeps_solver_caption_and_binding_refusals_in_wire_order() {
    let plan = contract::compile(
        r#"component App:
  state on = true
  state axis = "auto"
  view:
    view display="flex" direction="rtl":
      view display="grid" grid-template-columns="1fr"
      button -exact-press-haptic="selection":
        text "Save" text-align="start"
      view overflow-x=axis overflow-y="hidden"
      view direction=(on ? "rtl" : "ltr"):
        button "Next"
"#,
    )
    .unwrap();
    let links = Links {
        product: Some(&Product {
            flex: false,
            grid: false,
            buttons: true,
            bound_edges: &[],
        }),
        ..DYNAMIC
    };
    let mut sites = Vec::new();
    let report = links
        .admit_on(AdmissionHost::AppKit, &plan, |at, key| {
            sites.push((at, key.to_owned()));
        })
        .unwrap();
    use exact_plan::{BindingsId, NodesId};
    use AdmissionSite::{Binding, NodeBinding};
    assert_eq!(
        report.missing,
        [
            ("layout.button-text-direction", 2),
            ("layout.solver.flex", 1),
            ("layout.solver.grid", 1),
            ("style-binding.computed", 1),
            ("style-binding.control-inheritance", 1),
            ("value.style.press_haptic", 1),
        ]
        .into_iter()
        .map(|(key, n)| (key.to_owned(), n))
        .collect()
    );
    let mut expected: Vec<_> = [4, 5, 6, 15, 16, 17]
        .map(|i| (Binding(BindingsId(i)), "style-binding.implied".to_owned()))
        .into();
    expected.extend([
        (
            NodeBinding(NodesId(2), BindingsId(9)),
            "value.style.press_haptic".to_owned(),
        ),
        (
            NodeBinding(NodesId(4), BindingsId(12)),
            "style-binding.computed".to_owned(),
        ),
    ]);
    assert_eq!(sites, expected);
}

#[test]
fn deferred_overflow_reports_once_per_used_wire_binding_across_pages() {
    let mut plan = contract::compile(
        r#"component App:
  state axis = "auto"
  view:
    view overflow-x=axis
"#,
    )
    .unwrap();
    let row = plan.binding(exact_plan::BindingsId(0));
    plan.bindings.to_mut().resize(4100, row);
    let mut node = plan.node(exact_plan::NodesId(0));
    for i in [4096, 0, 4095, 4096] {
        node.bindings.start = i;
        plan.nodes.to_mut().push(node);
    }
    let mut sites = Vec::new();
    let links = Links {
        styles: None,
        ..DYNAMIC
    };
    let report = links
        .admit_with_binding_sites(&plan, |id, key| sites.push((id.0, key.to_owned())))
        .unwrap();
    let key = "style-binding.computed";
    assert_eq!(sites, [0, 4096, 4095].map(|i| (i, key.to_owned())));
    assert_eq!(report.missing, [(key.to_owned(), 3)].into());
}

#[test]
fn repeated_caption_styles_keep_the_same_verdict_across_binding_pages() {
    let mut plan = contract::compile(
        r#"component App:
  view:
    view direction="rtl" display="flex":
      button:
        text "First" text-align="center"
      view display="grid" grid-template-columns="1fr" text-align="start"
      button:
        text "Last" text-align="center"
"#,
    )
    .unwrap();
    let verdict = |plan: &Plan| {
        let mut sites = Vec::new();
        let report = DYNAMIC
            .admit_on(AdmissionHost::AppKit, plan, |site, key| {
                sites.push((site, key.to_owned()));
            })
            .unwrap();
        assert!(report.missing.is_empty(), "{:?}", report.missing);
        assert_eq!(report.used["layout.button-text-direction"], 2);
        (report.used, sites)
    };
    // The same declarations can be referenced on either side of a page boundary.
    let last = plan.nodes.len() - 1;
    let span = plan.nodes.to_mut()[last].bindings;
    let rows: Vec<_> = span.iter().map(|id| plan.binding(id)).collect();
    assert!(rows.len() >= 2);
    let (_, before) = state::work_tests::allocation_work(|| {
        verdict(&plan);
    });
    let initial = plan.bindings.len();
    plan.bindings.to_mut().resize(4095, rows[0]);
    plan.bindings.to_mut().extend(rows);
    let within = verdict(&plan);
    plan.nodes.to_mut()[last].bindings.start = 4095;
    let (_, after) = state::work_tests::allocation_work(|| {
        assert_eq!(within, verdict(&plan));
    });
    let additional = plan.bindings.len() - initial;
    println!("admission allocated {before} then {after} bytes with {additional} extra bindings");
    // Allow two bytes per index and two more on average for page headers and results.
    assert!(
        after <= before + 4 * additional,
        "{before} -> {after} bytes"
    );
}

#[test]
fn large_plan_box_cache_and_node_checks_preserve_exact_refusals_and_sites() {
    use exact_core::style_ir::StylePropId;
    use exact_plan::{BindingKind, BindingsId, NodesId};
    use vocab::StyleId;

    // 140+ nodes activate BoxCache (>= 128) while mixing distinct text literals,
    // direct vs nested images, border colours, display scope across arms, and
    // duplicate computed styles.
    let mut source = String::from(
        "component App:\n  state open = false\n  state show = true\n  state dir = \"rtl\"\n  view:\n    view display=\"flex\" flex-direction=\"column\":\n",
    );
    for i in 0..130 {
        source.push_str(&format!(
            "      view padding=8 background-color=\"#ffffff\":\n        text \"item-{i}\" color=\"#111827\"\n"
        ));
    }
    source.push_str(
        "      image \"a.png\" width=16 height=16\n      view:\n        image \"b.png\" width=16 height=16\n        image \"c.png\" width=16 height=16\n      view border-width=2 border-color=\"#112233\"\n      view border-width=2\n      view direction=dir:\n        button \"Go\"\n      if open:\n        view display=(show ? \"flex\" : \"none\"):\n          text \"arm-a\"\n      if !open:\n        view display=(show ? \"flex\" : \"none\"):\n          text \"arm-b\"\n",
    );
    let mut plan = contract::compile(&source).unwrap();
    assert!(plan.nodes.len() >= 128);

    // Mutate one cached text node's parent view to carry duplicate computed width
    // so BoxCache records and replays the gap, and verify a second identical node
    // also counts it.
    let dynamic_width = plan
        .bindings
        .iter()
        .enumerate()
        .find_map(|(i, b)| {
            (b.kind == BindingKind::Style && b.id == StyleId::Direction as u16)
                .then_some(BindingsId(i as u32))
        })
        .unwrap();
    let mut dup_row = plan.binding(dynamic_width);
    dup_row.id = StyleId::Width as u16;
    let dup_start = plan.bindings.len() as u32;
    plan.bindings.to_mut().push(dup_row);
    plan.bindings.to_mut().push(dup_row);
    let mut dup_node = plan.node(NodesId(1));
    dup_node.bindings.start = dup_start;
    dup_node.bindings.len = 2;
    plan.nodes.to_mut().push(dup_node);
    plan.nodes.to_mut().push(dup_node);

    // Re-encode and decode so fact_slots() deduplication exercises the full path.
    let encoded = plan.encode();
    let decoded = Plan::decode(&encoded).unwrap();
    let report = DYNAMIC
        .admit_on(AdmissionHost::AppKit, &decoded, |_, _| {})
        .unwrap();
    assert_eq!(
        report.used.get("style-binding.duplicate-computed"),
        Some(&2),
        "cached BoxStyle gap must be replayed on every matching node"
    );
    assert_eq!(
        report.missing.get("style-binding.control-inheritance"),
        Some(&1),
        "control_ancestors must still refuse computed direction on a control ancestor"
    );
    assert_eq!(
        report.used.get("layout.image-paint-order"),
        Some(&2),
        "direct vs nested image distinction and cached gap replay must be preserved"
    );
    assert_eq!(
        report.used.get("node.Text"),
        Some(&133),
        "all 130 distinct text literals plus button caption and 2 arm texts must be counted"
    );
    // Sanity check that StylePropId::WIDTH is still open-supported for dynamic lookup.
    assert!(crate::computed::open_style_supported(StylePropId::WIDTH));
}

#[test]
fn lazy_baked_operands_resolve_cold_when_region_open_styles_and_clear() {
    use exact_core::{
        layout_seam::Constraints,
        style_ir::{literal::Literal, StylePropId, StyleValue},
    };
    use exact_plan::{ActionsId, BindingKind, Value};
    use vocab::StyleId;

    let plan = contract::compile(
        r##"component App:
  state open = false
  state raw = "33.33%"
  state lh = 1.5
  action toggle:
    open = !open
  action setRaw(s: string):
    raw = s
  action setLh(v: number):
    lh = v
  view:
    column width=300:
      text "Header" color="#112233" testId="header"
      if open:
        column width=300:
          row width=raw height=12 testId="cold-bar"
          text "Body" line-height=lh testId="cold-text"
"##,
    )
    .unwrap();
    let encoded = plan.encode();
    let decoded = Plan::decode(&encoded).unwrap();
    let bounds = Constraints::new(400 * 64, 600 * 64);

    // Boot while the When region is closed (cold).
    let admitted = state::Admitted::<true, { u32::MAX }>::new(decoded.clone(), DYNAMIC).unwrap();
    let mut session = admitted.boot(1, bounds, "/", 0.0).unwrap();
    assert!(session.target("cold-bar").is_none());

    // Record canonical_encode before and after opening the cold region.
    let root = session.reader().node_at(0).unwrap().id;
    let mut before_bytes = Vec::new();
    let mut opaque = Vec::new();
    let mut violations = Vec::new();
    let mut work = 0;
    session.canonical_encode(
        &[root],
        Default::default(),
        &mut before_bytes,
        &mut opaque,
        &mut violations,
        &mut work,
    );
    assert!(before_bytes.starts_with(b"EXC1"));
    assert!(work > 0);

    // Dynamically open the cold region and verify lazy open-style resolution.
    session.action(ActionsId(0), &[]).unwrap();
    let bar = session.target("cold-bar").unwrap();
    assert_eq!(
        session.core().computed_style(bar).unwrap().width,
        StyleValue::Percent(3333)
    );

    // Update open dynamic width -> Clear keyword -> new percent value.
    session
        .action(ActionsId(1), &[Value::str("unset")])
        .unwrap();
    assert_eq!(
        session.core().computed_style(bar).unwrap().width,
        StyleValue::Auto
    );
    session.action(ActionsId(1), &[Value::str("75%")]).unwrap();
    assert_eq!(
        session.core().computed_style(bar).unwrap().width,
        StyleValue::Percent(7500)
    );

    // Update dynamic line-height inside the opened region.
    session.action(ActionsId(2), &[Value::Number(2.0)]).unwrap();
    let cold_text = session.target("cold-text").unwrap();
    assert_eq!(
        session
            .core()
            .computed_style(cold_text)
            .unwrap()
            .text
            .start
            .line_height(16.0),
        Some(32.0)
    );

    // Verify canonical_encode changes after state mutation and stays deterministic.
    let (mut after_a, mut after_b) = (Vec::new(), Vec::new());
    session.canonical_encode(
        &[root],
        Default::default(),
        &mut after_a,
        &mut opaque,
        &mut violations,
        &mut work,
    );
    session.canonical_encode(
        &[root],
        Default::default(),
        &mut after_b,
        &mut opaque,
        &mut violations,
        &mut work,
    );
    assert_eq!(after_a, after_b);
    assert_ne!(before_bytes, after_a);

    // Verify direct baked::mount_operands lookup for both literal (None) and dynamic (set/clear)
    // nodes inside the cold region.
    let (lit_node, bar_node) = (
        decoded
            .nodes
            .iter()
            .enumerate()
            .find_map(|(i, n)| {
                (n.arm.is_some()
                    && n.bindings.iter().any(|id| {
                        let b = decoded.binding(id);
                        b.kind == BindingKind::Style
                            && b.id == StyleId::Width as u16
                            && crate::code::Scan::scalar(&decoded.code_at(b.expr)).is_some()
                    }))
                .then_some(i as u32)
            })
            .unwrap(),
        decoded
            .nodes
            .iter()
            .enumerate()
            .find_map(|(i, n)| {
                (n.arm.is_some()
                    && n.bindings.iter().any(|id| {
                        let b = decoded.binding(id);
                        b.kind == BindingKind::Style
                            && b.id == StyleId::Width as u16
                            && crate::code::Scan::scalar(&decoded.code_at(b.expr)).is_none()
                    }))
                .then_some(i as u32)
            })
            .unwrap(),
    );
    let operands = crate::baked::mount_operands(&PlanRef::new(decoded), DYNAMIC, true).unwrap();
    let values = operands.values().unwrap();
    assert_eq!(
        values.get(
            Some(lit_node),
            StylePropId::WIDTH,
            true,
            Literal::Str("66.67%")
        ),
        None
    );
    assert_eq!(
        values.get(
            Some(bar_node),
            StylePropId::WIDTH,
            true,
            Literal::Str("66.67%")
        ),
        Some(StyleValue::Percent(6667))
    );
    assert!(values.clears(
        Some(bar_node),
        StylePropId::WIDTH,
        true,
        Literal::Str("unset")
    ));
}
