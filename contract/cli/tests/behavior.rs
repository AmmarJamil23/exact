//! The captured corpus observations and typed refusals (LLP 1177 §3).
//! Kept separate from CLI integration tests so the gate can run them alone.

#[path = "support/core_runner.rs"]
pub(crate) mod exact_runner;

#[path = "it/corpus.rs"]
mod corpus;

#[path = "read_after_write.rs"]
mod read_after_write;

#[path = "control_names.rs"]
mod control_names;

#[path = "behavior/conditional_attribute_selection.rs"]
mod conditional_attribute_selection;

#[path = "../../tests/account.rs"]
mod account;

#[path = "behavior/action_bodies.rs"]
mod action_bodies;

#[path = "behavior/duo_lab.rs"]
mod duo_lab;

#[test]
fn conditional_description_uses_the_runner_region_links() {
    use exact_engine_api::{Engine, Viewport};
    let plan = contract::compile(
        r#"component App:
  state shown = true
  view:
    view font-size=16:
      view height=8
      if shown:
        dl:
          dt:
            text "Day"
          dd:
            text "24 h"
      view height=8
"#,
    )
    .unwrap();
    let viewport = Viewport {
        width: 200.,
        height: 100.,
        font: 16.,
    };
    let mut engine = exact_runner::from_plan_viewport(plan, 1, viewport).unwrap();
    engine.open("/").unwrap();
    let scene = engine.take_revision().unwrap().unwrap();
    let list = scene.nodes.iter().find(|n| n.children_count == 2).unwrap();
    let detail = scene.children[list.children_offset as usize + 1];
    let row = scene.nodes.iter().find(|n| n.node == detail).unwrap();
    assert_eq!((list.y, row.x, row.width), (24., 40., 160.));
}

#[test]
fn lifted_actions_capture_only_the_inputs_their_calls_read() {
    use exact_plan::{Plan, Value};
    use exact_runner::{Event, Kernel, Runner};

    let source = r#"component App:
  state result = ""
  action record(tag: string, value: number):
    result = `${tag}=${value}`
  provide:
    scale = 3
    unused = 99
  view:
    column:
      Panel(step=2, base=5, save=record("save"), reset=record("reset"))
      text result

component Panel:
  props:
    step: number
    base: number
    save: action
    reset: action
  inject:
    scale: number
    unused: number
  state count = 0
  derive scaled = base * scale
  derive total = scaled + 1
  action bump:
    count = count + step
  action submit:
    if total > 0:
      commit(total)
  action commit(base: number):
    bump()
    save(base)
  action clear:
    reset(0)
  view:
    column:
      button press=bump testId="bump":
        text `${count}` testId="count"
      Leaf(run=submit)
      button "Clear" press=clear testId="clear"

component Leaf:
  props:
    run: action
  action go:
    run()
  view:
    button "Go" press=go testId="go"
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    // Expanded calls have no dispatch rows. Give both helpers a direct handler
    // in a second plan so their individual capture lists remain observable.
    for name in ["submit#1", "commit#1"] {
        assert!(!plan.actions.iter().any(|a| plan.str(a.name) == name));
    }
    let direct = source.replace(
        "      Leaf(run=submit)",
        "      Leaf(run=submit)\n      button \"Submit\" press=submit\n      button \"Commit\" press=commit(1)",
    );
    let direct = Plan::decode(&contract::compile(&direct).unwrap().encode()).unwrap();
    fn params<'a>(plan: &'a Plan, name: &str) -> Vec<&'a str> {
        let action = plan
            .actions
            .iter()
            .find(|a| plan.str(a.name) == name)
            .unwrap();
        let range = action.params;
        plan.params[range.start as usize..(range.start + range.len) as usize]
            .iter()
            .map(|p| plan.str(p.name))
            .collect::<Vec<_>>()
    }
    assert_eq!(params(&plan, "bump#1"), ["@capture:1:0"]);
    assert_eq!(
        params(&direct, "submit#1"),
        [
            "@capture:1:0",
            "@capture:1:1",
            "@capture:1:2",
            "@capture:1:a2:0"
        ]
    );
    assert_eq!(
        &params(&direct, "commit#1")[..2],
        ["@capture:1:0", "@capture:1:a2:0"]
    );
    assert_eq!(params(&direct, "commit#1").len(), 3);
    assert_eq!(params(&plan, "clear#1"), ["@capture:1:a3:0"]);
    assert_eq!(params(&plan, "go#2").len(), 4);
    assert_eq!(
        plan.handlers.iter().map(|h| h.args.len).collect::<Vec<_>>(),
        [1, 4, 1]
    );
    let mut runner =
        Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    for (id, result) in [("bump", ""), ("go", "save=16"), ("clear", "reset=0")] {
        let kernel = runner.kernel();
        let view = kernel
            .node_by_key(kernel.find_by_test_id(id)[0])
            .unwrap()
            .id;
        runner.dispatch(view, Event::Press).unwrap();
        assert_eq!(runner.slot("result"), Some(&Value::str(result)));
    }
    assert_eq!(runner.slot("count#1"), Some(&Value::Number(4.0)));
}
