use exact_plan::{ActionsId, Plan, SlotsId, Value};

#[path = "state/design.rs"]
mod design;

fn compile(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

#[test]
fn a_trap_after_a_write_preserves_slot_derive_scene_and_the_next_action() {
    let mut p = compile("component App\n  state a = \"old\"\n  state b = 2\n  derive label = a\n  action broken\n    a = \"new\"\n    b = 3\n  action good\n    a = \"ok\"\n  view\n    text label\n");
    let body = p.actions[0].body;
    let bytes = p.code(body);
    let str_operand = bytes[1..5].to_vec();
    let mut wrong = bytes.to_vec();
    let at = 10;
    assert_eq!(wrong[at], exact_plan::Opcode::Number as u8);
    wrong.splice(
        at..at + 9,
        [vec![exact_plan::Opcode::Str as u8], str_operand].concat(),
    );
    p.actions[0].body = exact_plan::Code {
        offset: p.code.len() as u32,
        len: wrong.len() as u32,
    };
    p.code.to_mut().extend(wrong);
    let p = Plan::decode(&p.encode()).unwrap();
    let mut s = exact_core_link::boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
        .unwrap();
    let old = s.take_revision().unwrap();
    s.acknowledge(old.epoch).unwrap();
    assert_eq!(
        s.action(ActionsId(0), &[]),
        Err(exact_core_plan::ActionError::SlotType { slot: "b".into() })
    );
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::str("old")));
    assert_eq!(s.slot(SlotsId(1)), Some(&Value::Number(2.0)));
    assert_eq!(s.derive(exact_plan::DerivesId(0)), Some(&Value::str("old")));
    assert_eq!(s.reader().node_at(0).unwrap().text, "old");
    assert!(s.take_revision().is_none());
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(s.reader().node_at(0).unwrap().text, "ok");
}

/// The clock limit is the session's, whether or not the plan has state.
#[test]
fn the_clock_limit_holds_with_and_without_state() {
    const MAX: f64 = 9_007_199_254_740_991.;
    for source in [
        include_str!("../../../apps/hello/app.contract"),
        "component App\n  state n = 1\n  view\n    text \"x\"\n",
    ] {
        let p = contract::compile(source).unwrap();
        let mut s = exact_core_link::boot_at(
            &p,
            1,
            Default::default(),
            "/",
            MAX - 1.,
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
        s.advance(1.).unwrap();
        assert_eq!(
            s.advance(1.),
            Err(exact_core_plan::ActionError::ClockOutOfRange)
        );
        s.advance(0.).unwrap();
    }
}

#[test]
fn live_design_replacement_preserves_non_keyed_and_keyed_dynamic_widths() {
    use exact_core::{layout_seam::Constraints, style_ir::StyleValue};
    use exact_core_plan::{PlanRef, StyleColumn};

    let source = r##"component App:
  state raw = "50%"
  state flag = true
  action setRaw(s: string):
    raw = s
  view:
    column width=300:
      text "Label" color="#112233" testId="label"
      row width=raw height=12 testId="static-bar"
"##;
    let loops = r#"      for k in [1, 2] key=k:
        row width=(flag ? 2 : 1) height=4
      for id in [1] key=id:
        row width=raw height=12 testId="keyed-bar"
"#;
    let bounds = Constraints::new(400 * 64, 600 * 64);
    for extra in ["", loops] {
        let mut base = contract::compile(&format!("{source}{extra}")).unwrap();
        let word = base.strings.iter().position(|s| s == "#112233").unwrap();
        base.strings.set(word, "accent");
        let with_accent = |colour: &str| {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(base.clone());
            builder.theme_entry("accent", "", colour);
            builder.finish().unwrap()
        };
        let mut session =
            exact_core_link::boot(&with_accent("#112233"), 7, bounds, StyleColumn::Ios).unwrap();
        let root = session.reader().node_at(0).unwrap().id;
        let label = session.target("label").unwrap();
        let mut bars = vec![session.target("static-bar").unwrap()];
        if !extra.is_empty() {
            bars.push(session.target("keyed-bar").unwrap());
        }
        for (raw, accent, expected) in [
            ("66.6666667%", 0x445566, StyleValue::Percent(6667)),
            ("UnSeT", 0x778899, StyleValue::Auto),
            ("75%", 0xaabbcc, StyleValue::Percent(7500)),
        ] {
            session.action(ActionsId(0), &[Value::str(raw)]).unwrap();
            session
                .replace_design_plan(
                    PlanRef::new(with_accent(&format!("#{accent:06x}"))),
                    exact_core_link::dynamic(StyleColumn::Ios),
                    &[root],
                )
                .unwrap();
            let reader = session.reader();
            assert_eq!(
                reader.get(label).unwrap().layout.unwrap().color,
                accent << 8 | 0xff
            );
            for &bar in &bars {
                assert_eq!(
                    session.core().computed_style(bar).unwrap().width,
                    expected,
                    "{raw}"
                );
                if let StyleValue::Percent(points) = expected {
                    let width = reader.get(bar).unwrap().layout.unwrap().rect.width as f64 / 64.;
                    assert!(
                        (width - 300. * f64::from(points) / 10000.).abs() <= 1. / 64.,
                        "{raw}: {width}"
                    );
                }
            }
        }
    }
}

#[test]
fn bound_rem_box_styles_update_with_root_font_command_and_match_open_parser() {
    use exact_core::{layout_seam::Constraints, style_ir::StyleValue};
    use exact_core_plan::{Declaration, StyleColumn};
    use exact_kernel_style::StyleId;
    use exact_plan::BindingKind;

    let plan = compile(
        r#"component App:
  state open = true
  action toggle:
    open = !open
  action enlarge:
    setRootFontSize(24)
  view:
    column font-size=12 gap=(open ? "0.25rem" : "0.5rem") testId="stack":
      view height=(open ? "2.5rem" : "1.75rem") padding-left=(open ? "0.75rem" : "0px") margin-top=(open ? "-0.25rem" : "0px") min-width=(open ? "10rem" : "4rem") testId="box"
"#,
    );
    let admission = exact_core_link::admit(&plan).unwrap();
    assert!(admission.missing.is_empty(), "{:?}", admission.missing);

    for (style_id, raw, expected) in [
        (StyleId::Height, "2.5rem", Some(2.5f32)),
        (StyleId::Height, "-1rem", None),
        (StyleId::PaddingLeft, "0.75rem", Some(0.75)),
        (StyleId::PaddingLeft, "-0.5rem", None),
        (StyleId::MarginTop, "-0.25rem", Some(-0.25)),
        (StyleId::RowGap, "0.25rem", Some(0.25)),
        (StyleId::RowGap, "-0.25rem", None),
        (StyleId::MinWidth, "10rem", Some(10.0)),
        (StyleId::MinWidth, "-1rem", None),
    ] {
        let binding = plan
            .bindings
            .iter()
            .find(|b| b.kind == BindingKind::Style && b.id == style_id as u16)
            .unwrap();
        assert_eq!(
            exact_core_plan::parse_scalar_open(&plan, &binding, &Value::str(raw)),
            expected.map(|n| Declaration::Set(StyleValue::Rem(n.to_bits()))),
            "{style_id:?} {raw}"
        );
    }

    let space = Constraints::new(400 * 64, 600 * 64);
    let mut session = exact_core_link::boot(&plan, 1, space, StyleColumn::Web).unwrap();
    let stack = session.target("stack").unwrap();
    let boxed = session.target("box").unwrap();
    let points = |v: f32| StyleValue::Points(v.to_bits());

    assert_eq!(
        session.core().computed_style(boxed).unwrap().height,
        points(40.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().padding[3],
        points(12.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().margin[0],
        points(-4.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().limits[0][0],
        points(160.0)
    );
    assert_eq!(
        session.core().computed_style(stack).unwrap().gap,
        [points(4.0); 2]
    );

    session.action(ActionsId(1), &[]).unwrap();
    assert_eq!(
        session.core().computed_style(boxed).unwrap().height,
        points(60.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().padding[3],
        points(18.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().margin[0],
        points(-6.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().limits[0][0],
        points(240.0)
    );
    assert_eq!(
        session.core().computed_style(stack).unwrap().gap,
        [points(6.0); 2]
    );

    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        session.core().computed_style(boxed).unwrap().height,
        points(42.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().padding[3],
        StyleValue::Length(0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().margin[0],
        StyleValue::Length(0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().limits[0][0],
        points(96.0)
    );
    assert_eq!(
        session.core().computed_style(stack).unwrap().gap,
        [points(12.0); 2]
    );
}

#[test]
fn conditional_height_checks_defaults_at_mount_and_open_writes_at_commit() {
    let plan = |initial: &str, next: &str| {
        compile(&format!(
            r#"component App:
  state height = "{initial}" persist
  state tall = true
  action change:
    height = "{next}"
  view:
    column:
      if true:
        text "First" line-height=(tall ? height : "24px")
"#
        ))
    };
    let missing = exact_core_link::admit(&plan("1.5", "20px"))
        .unwrap()
        .missing;
    assert!(
        missing.contains_key("regions.style-binding.computed"),
        "{missing:?}"
    );
    let plan = plan("20px", "1.5");
    let mut session = exact_core_link::boot(
        &plan,
        1,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let error = session.action(ActionsId(0), &[]).unwrap_err();
    assert!(format!("{error:?}").contains("MalformedStyle"), "{error:?}");
    assert_eq!(
        session.slot(SlotsId(0)).and_then(Value::as_str),
        Some("20px")
    );
}

fn heights(p: &Plan) -> (Vec<Value>, bool) {
    let binding = p
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::LineHeight as u16
        })
        .unwrap();
    exact_core_plan::LineHeights::known(p, &binding)
}

fn open_heights(p: &Plan) -> Vec<Value> {
    let (values, closed) = heights(p);
    assert!(!closed);
    values
}

#[test]
fn height_templates_map_a_fixed_suffix_without_crossing_two_choices() {
    let choices = |expr: &str| {
        let p = compile(&format!(
            r#"fn named(s: string) -> string = `${{s}}.md`
component App:
  state a = true
  state b = false
  view:
    text "Line" line-height={expr}
"#
        ));
        open_heights(&p)
    };
    let values = choices(r#"named(a ? "space" : "radius")"#);
    assert!(values.contains(&Value::str("space.md")));
    assert!(values.contains(&Value::str("radius.md")));
    assert!(choices(r#"((a ? "space." : "radius.") + (b ? "md" : "sm"))"#).is_empty());
}

#[test]
fn shared_height_choices_do_not_multiply_paths() {
    use std::fmt::Write;
    let chain = |steps: usize, offset: usize| {
        let mut source = String::from(
            r#"component App:
  state height = "26px" persist
  state tall = false
  action change:
    let h0 = "space.sm"
    let h1 = "space.md"
"#,
        );
        for i in 2..=steps {
            writeln!(source, "    let h{i} = tall ? h{} : h{}", i - 1, i - offset).unwrap();
        }
        writeln!(
            source,
            "    height = h{steps}\n  view:\n    text \"A\" line-height=height"
        )
        .unwrap();
        open_heights(&compile(&source))
    };
    // The same result survives hundreds of aliases without copying either arm.
    assert_eq!(chain(400, 1), [Value::str("26px"), Value::str("space.md")]);
    // Crossed dependencies must not enumerate all paths or close a partial result.
    let values = chain(48, 2);
    assert_eq!(values.len(), 3);
    for expected in ["26px", "space.md", "space.sm"] {
        assert!(values.contains(&Value::str(expected)));
    }
}

#[test]
fn a_height_prefix_survives_other_operands_in_a_choice() {
    for expr in [
        r#"(mode == "large" ? "md" : "sm")"#,
        r#"(!([mode].map((s, i) => s == "").length == 0) ? "md" : "sm")"#,
        r#"(match option { case some(n) => "md", case none => "sm" })"#,
    ] {
        let p = compile(&format!(
            r#"component App:
  state mode = "large"
  state option = some(1)
  view:
    text "A" line-height=("space." + {expr})
"#
        ));
        let values = open_heights(&p);
        for expected in ["space.md", "space.sm"] {
            assert!(values.contains(&Value::str(expected)), "{expr} {values:?}");
        }
    }
}

#[test]
fn a_derived_fixed_height_remains_closed() {
    let p = compile(
        r#"fn named(s: string) -> string = `space.${s}`
component App:
  derive h = named("md")
  view:
    text "A" line-height=h
"#,
    );
    assert_eq!(heights(&p), (vec![Value::str("space.md")], true));
}

#[test]
fn a_height_read_in_a_cycle_can_still_supply_another_arm() {
    let p = compile(
        r#"component App:
  state a = "space.md" persist
  state b = "20px"
  action swap:
    let t = a
    a = b
    b = t
  view:
    text "A" line-height=(a != "" ? b : "24px")
"#,
    );
    let values = open_heights(&p);
    for expected in ["space.md", "20px", "24px"] {
        assert!(values.contains(&Value::str(expected)), "{values:?}");
    }
}

#[test]
fn interned_action_bodies_leave_room_for_a_distinct_height_writer() {
    use std::fmt::Write;
    let mut src = String::from("component App:\n  state height = \"20px\" persist\n");
    for n in 0..200 {
        writeln!(src, "  action small{n}:\n    height = \"space.sm\"").unwrap();
    }
    src.push_str(
        "  action large:\n    height = \"space.md\"\n  view:\n    text \"A\" line-height=height\n",
    );
    let p = compile(&src);
    assert_eq!(p.actions[0].body, p.actions[199].body);
    let values = open_heights(&p);
    assert_eq!(values, ["20px", "space.sm", "space.md"].map(Value::str));
}

#[test]
fn a_large_height_template_spends_budget_on_bytes() {
    let p = compile(&format!(
        r#"component App:
  state query = "md" persist
  view:
    text "A" line-height=("{}" + query)
"#,
        "x".repeat(65_536)
    ));
    assert!(open_heights(&p).is_empty());

    // Small literals also expand quickly when a local is reused on both sides.
    use std::fmt::Write;
    let mut src = String::from(
        r#"component App:
  state height = "26px" persist
  action change:
    let h0 = "x"
"#,
    );
    for i in 0..20 {
        writeln!(src, "    let h{} = h{i} + h{i}", i + 1).unwrap();
    }
    src.push_str("    height = h20\n  view:\n    text \"A\" line-height=height\n");
    let values = open_heights(&compile(&src));
    assert_eq!(values.len(), 1);
    assert_eq!(values[0], Value::str("26px"));
}

#[test]
fn unrelated_guard_reads_leave_room_for_height_writers() {
    for numeric in [false, true] {
        use std::fmt::Write;
        let mut src = String::from("component App:\n  state height = \"26px\" persist\n");
        let mut guards = Vec::new();
        for n in 0..16 {
            if numeric {
                writeln!(src, "  state x{n} = {n}").unwrap();
                guards.push(format!("x{n}"));
            } else {
                writeln!(
                    src,
                    "  state items{n} = [1]\n  state x{n} = {n}\n  derive set{n} = x{n} > 0"
                )
                .unwrap();
                guards.push(format!("items{n}.length > 0 && set{n}"));
            }
        }
        let guard = if numeric {
            format!("{} > 0", guards.join(" + "))
        } else {
            guards.join(" && ")
        };
        for n in 0..512 {
            writeln!(src, "  action small{n}:\n    height = \"space.sm\"").unwrap();
        }
        writeln!(
            src,
            r#"  action large:
    height = "space.md"
  view:
    text "A" line-height=({} ? height : "24px")"#,
            guard
        )
        .unwrap();
        let values = open_heights(&compile(&src));
        for expected in ["26px", "space.md", "space.sm", "24px"] {
            assert!(values.contains(&Value::str(expected)), "{values:?}");
        }
    }
}

#[test]
fn optional_height_reads_keep_the_initial_payload_and_writes() {
    let p = compile(
        r#"component App:
  state size = some("space.md")
  action change:
    size = some("space.sm")
  view:
    text "A" line-height=(match size { case some(h) => h, case none => "20px" })
"#,
    );
    let values = open_heights(&p);
    for expected in ["space.md", "space.sm", "20px"] {
        assert!(values.contains(&Value::str(expected)), "{values:?}");
    }
}

#[test]
fn a_deep_guard_does_not_hide_the_height_of_a_shallower_alias() {
    use std::fmt::Write;
    let mut src = String::from(
        r#"component App:
  state saved = "space.md" persist
  derive h0 = saved
"#,
    );
    for n in 0..32 {
        writeln!(src, "  derive h{} = h{n}", n + 1).unwrap();
    }
    src.push_str(
        r#"  view:
    text "A" line-height=(h32 != "" ? h8 : "20px")
"#,
    );
    let values = open_heights(&compile(&src));
    assert!(values.contains(&Value::str("space.md")), "{values:?}");
}
