use super::*;

#[test]
fn decoded_input_rechecks_the_selected_mask_and_any_detached_plan() {
    use exact_plan::table_id::ALL_MASK;
    type Product = Admitted<true, { u32::MAX }>;
    const TABLES: u128 = DYNAMIC.inspection_tables::<{ u32::MAX }>();
    let bytes = hello().encode();
    let input = PlanInput::decode::<TABLES>(&bytes).unwrap();
    let mut copy = input.plan().clone();
    PlanRef::make_mut(&mut copy).bindings.to_mut()[0].expr.len = u32::MAX;
    let refused = Product::new(copy, DYNAMIC).err().unwrap();
    assert!(refused.contains("invalid format-7 plan"), "{refused}");
    let admitted = Product::new(input, DYNAMIC).unwrap();
    assert_eq!(admitted.used(), &DYNAMIC.admit(&hello()).unwrap().used);
    let mut extracted = PlanInput::decode::<TABLES>(&bytes).unwrap().into_plan();
    PlanRef::make_mut(&mut extracted).nodes.to_mut()[0].parent =
        Some(exact_plan::NodesId(u32::MAX));
    assert!(Product::new(extracted, DYNAMIC).is_err());

    let mut bad = hello();
    bad.kernel_schema_digest ^= 1;
    let wrong_schema = PlanInput::decode::<TABLES>(&bad.encode()).unwrap();
    assert!(Product::new(wrong_schema, DYNAMIC)
        .err()
        .unwrap()
        .contains("schema digest"));
    let pc = bad.binding(exact_plan::BindingsId(0)).expr.offset as usize;
    bad.code.to_mut()[pc] = u8::MAX;
    assert!(matches!(
        PlanInput::decode::<TABLES>(&bad.encode()),
        Err(exact_plan::PlanError::BadCode { .. })
    ));

    let pages = contract::compile(
        r#"type Page = { token: string? }
source feed(c: string?) -> Page:
  url "https://requests.example/feed"
component App:
  resource rows = feed(c) pages c: string next p => p.token limit 2
  view:
    text "Feed"
"#,
    )
    .unwrap()
    .encode();
    assert!(PlanInput::decode::<TABLES>(&pages).is_err());
    let wide = PlanInput::decode::<ALL_MASK>(&pages).unwrap();
    let expected = DYNAMIC.admit(wide.plan()).err().unwrap();
    assert!(expected.contains("resource_pages"), "{expected}");
    assert_eq!(Product::new(wide, DYNAMIC).err(), Some(expected));
}

fn framed_calls() -> Plan {
    let source = include_str!("../../tests/fixtures/display-length-fill.contract");
    let p = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    Plan::decode(&p.encode()).unwrap()
}

#[test]
fn component_indexes_keep_fill_regions_and_first_definition_and_call_order() {
    let mut p = framed_calls();
    let def = p.component_defs.at(0).clone();
    let root = p
        .nodes
        .iter()
        .find(|n| n.arm == Some(def.arm) && n.parent.is_none())
        .unwrap();
    let expected = p
        .region(p.arm(p.component_uses.at(0).arm.unwrap()).region)
        .parent;
    assert!(expected.is_some());
    p.component_uses.to_mut()[1].arm = None;
    p.component_uses.to_mut()[1].parent = None;
    p.validate().unwrap();
    assert_eq!(p.layout_parents()(&root), expected);
    let check = |p: &Plan| {
        let marks = p.component_regions();
        assert!(marks.iter().filter(|&&x| x).count() >= 3);
        for (i, &mark) in marks.iter().enumerate() {
            assert_eq!(mark, p.is_component_region(exact_plan::RegionsId(i as u32)));
        }
        let parent = p.layout_parents();
        for node in p.nodes.iter() {
            assert_eq!(
                parent(&node),
                exact_core_regions::template::layout_parent(p, &node)
            );
        }
    };
    check(&p);
    p.component_defs.to_mut().push(def);
    for site in p.component_uses.to_mut() {
        site.def = exact_plan::ComponentDefsId(1);
    }
    p.validate().unwrap();
    assert_eq!(p.layout_parents()(&root), None);
    check(&p);
}

#[test]
fn display_sources_follow_a_single_fill_but_refuse_ambiguous_callers() {
    let mut p = framed_calls();
    let fill = p.component_use_frames.at(0).slot_arm;
    let arm = p.component_uses.at(0).arm.unwrap();
    let source = |p: &Plan, arm| display_scope::guard_source(p, arm, 0, Opcode::LoadItem);
    let expected = Some(p.region(p.arm(arm).region).clone());
    assert_eq!(source(&p, Some(arm)), expected);
    assert_eq!(source(&p, fill), expected);
    assert!(display_scope::guard_source(&p, fill, 1, Opcode::LoadItem).is_none());
    p.component_use_frames.to_mut()[1].slot_arm = fill;
    p.validate().unwrap();
    assert_eq!(source(&p, fill), None);
    assert_eq!(source(&p, Some(arm)), expected);
}

#[test]
fn component_frame_arity_uses_the_first_definition_frame() {
    let mut p = framed_calls();
    let empty = exact_plan::ComponentDefFramesRow {
        def: p.component_uses.at(0).def,
        slots: Default::default(),
        action_props: Default::default(),
    };
    let mut one = empty.clone();
    one.action_props.len = 1;
    p.component_def_frames = vec![empty, one].into();
    p.validate().unwrap();
    p.component_def_frames.to_mut().reverse();
    assert!(matches!(
        p.validate(),
        Err(exact_plan::PlanError::BadReference {
            table: "component_use_frames",
            field: "action_args",
            ..
        })
    ));
}
