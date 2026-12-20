use super::*;
use exact_plan::{ResourcesId, ResourcesRow};

fn compiled() -> exact_plan::Plan {
    contract::compile("type Viewport = {\n  width: number,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Viewport\n  view:\n    text `${viewport.width}`\n").unwrap()
}

#[test]
fn seeded_transactional_sample_requires_commit_and_rollback_hooks() {
    let plan =
        contract::compile(include_str!("../tests/fixtures/viewport/gated.contract")).unwrap();
    let plan = Plan::new(&plan);
    let runtime = crate::mutation::full_transaction();
    for blur in [false, true] {
        plan.facts.route_blur.set(blur);
        let wire = |source| platform_wire(&plan, source);
        let wired = wire(runtime.clone()).unwrap();
        assert_eq!(wired.contains("putBack(saved);prepared=view();"), !blur);
        for anchor in [
            "const saved=snapshot();",
            "commitView();",
            "putBack(saved);forced.clear();",
        ] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(wire(runtime.replace(anchor, &replacement))
                    .unwrap_err()
                    .contains(anchor));
            }
        }
    }
}

#[test]
fn seeded_platform_counter_hooks_require_one_anchor() {
    let wire = |source: &str| platform_helpers(source, true, false, true, false);
    assert!(wire(PLATFORM_RUNTIME).is_ok());
    for anchor in [
        "/*platform.sample*/",
        "/*platform.capability*/",
        "/*platform.indices*/",
        "/*platform.index-invalid*/",
        "/*platform.turn-facts*/",
        "/*platform.gate-read*/",
        "/*platform.gate-dirty*/",
        "/*platform.replay*/",
        "/*platform.gate*/",
    ] {
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(
                wire(&PLATFORM_RUNTIME.replace(anchor, &replacement)).is_err(),
                "{anchor}"
            );
        }
    }
}

#[test]
fn viewport_refusals_name_the_condition_and_its_fix() {
    type RefusalCase = (fn(&mut ResourcesRow), &'static str, &'static str);

    let compiled = compiled();
    let cases: [RefusalCase; 7] = [
        (|r| r.args.len = 1, "arguments", "Call exactViewport()"),
        (|r| r.keep = true, "keep", "Remove keep"),
        (
            |r| r.reader = true,
            "store reader",
            "answered by exactViewport()",
        ),
        (
            |r| r.initial.len = 1,
            "initial value",
            "let the document answer",
        ),
        (
            |r| r.placeholder = Some(ResourcesId(0)),
            "placeholder",
            "Remove the else clause",
        ),
        (
            |r| r.placeholder_value.len = 1,
            "placeholder",
            "Remove the else clause",
        ),
        (|r| r.each.len = 1, "request family", "inside the component"),
    ];
    for development in [false, true] {
        let mut plan = Plan::new(&compiled);
        plan.facts.development = development;
        platform_row(&plan, &plan.resources[0]).unwrap();
        for (mutate, condition, fix) in cases {
            let mut row = plan.resources[0].clone();
            mutate(&mut row);
            let reason = platform_row(&plan, &row).unwrap_err();
            assert!(
                reason.contains(condition) && reason.contains(fix),
                "{reason}"
            );
        }
    }
}

#[test]
fn data_bake_cannot_turn_a_viewport_declaration_into_a_store_reader() {
    let mut plan = compiled();
    let before = plan.resources[0].clone();
    let mut baked = contract::bake(plan.clone(), ()).unwrap();
    assert_ne!(baked.resources[0].initial, before.initial);
    baked.resources[0].reader = true;
    assert!(platform_row(&Plan::new(&baked), &baked.resources[0]).is_err());
    preserve_viewport_rows(&mut plan, |plan| {
        *plan = baked;
        Ok::<_, ()>(())
    })
    .unwrap();
    assert_eq!(plan.resources[0], before);
    platform_row(&Plan::new(&plan), &plan.resources[0]).unwrap();
}

#[test]
fn web_wrapper_is_present_before_the_first_page_sample() {
    let source = r#"type Page = { onLine: bool, platform: string }
component App:
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform == "web" && pending(page) && !current(page) && !page.onLine:
        text "Web" testId="web"
"#;
    let plan = contract::compile(source).unwrap();
    let mut plan = Plan::new(&plan);
    let document = plan.boot("/").unwrap();
    assert_eq!(document.find_views_by_test_id("web").len(), 1);
    let page = document.resource("page").unwrap();
    let name = plan.resources[0].name.0;
    plan.facts.viewport_bake.insert(name, (page.clone(), false));
    let adoption = page_platform(&plan, &plan.resources[0]).unwrap();
    assert!(adoption.contains(&format!(
        "value:{},enabled:true,pending:true",
        value(page).unwrap()
    )));
}
