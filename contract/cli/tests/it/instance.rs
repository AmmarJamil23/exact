//! LLP 1017 P4c: per-instance state, proven on the runner — a row's state
//! follows its key, a use's own state is its own, and neither leaks.

use crate::source::{boxed, Read, Source};
use exact_kernel::{Kernel, PropValue};
use exact_plan::builder::PlanBuilder;
use exact_plan::{SlotsId, TypeKind, Value};
use exact_runner::{DataError, DataSource, Event, Runner, RunnerError};
use std::path::Path;

#[derive(Default)]
struct Stations;

impl DataSource for Stations {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        let station = |id: &str, name: &str| Value::record(vec![Value::str(id), Value::str(name)]);
        match source {
            "stations" => {
                let asc = args.first().and_then(Value::as_str) == Some("asc");
                let mut rows = vec![station("mv", "Mountain View"), station("pa", "Palo Alto")];
                if !asc {
                    rows.reverse();
                }
                Ok(Value::list(rows))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

fn corpus(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn derived_row_state_in_action_props_uses_resolved_types_and_child_spans() {
    #[derive(Default)]
    struct Profile {
        saved: Vec<Value>,
    }
    impl DataSource for Profile {
        fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
            Ok(match source {
                "app" => Value::record(vec![
                    Value::Bool(false),
                    Value::record(vec![Value::str("1"), Value::str("Alice")]),
                ]),
                "command" => {
                    self.saved.push(args[1].clone());
                    Value::record(vec![Value::Bool(true)])
                }
                _ => return Err(DataError::UnknownSource(source.into())),
            })
        }
    }
    let source = corpus("instance-args.contract");
    for source in [
        source.clone(),
        source
            .replace("Screen(entry=e, data=data, save=save)", "Screen(entry=e)")
            // Bare names provide the values of those names (LLP 1035.005.000 D9).
            .replace(
                "  view\n    main",
                "  provide\n    data\n    save\n  view\n    main",
            )
            .replace("    data: App", "  inject\n    data: App"),
    ] {
        let plan = contract::compile(&source).unwrap();
        let mut r = Runner::boot(
            exact_plan::Plan::decode(&plan.encode()).unwrap(),
            boxed(Profile::default()),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let view = |r: &Runner<Source>, id: &str| {
            r.kernel()
                .node_by_key(r.kernel().find_by_test_id(id)[0])
                .unwrap()
                .id
        };
        r.dispatch(view(&r, "save-profile"), Event::Press).unwrap();
        r.dispatch(
            view(&r, "profile-name"),
            Event::Input("Edited Alice".into()),
        )
        .unwrap();
        r.dispatch(view(&r, "save-profile"), Event::Press).unwrap();
        assert_eq!(
            r.source_ref::<Profile>().saved,
            [Value::str("Alice"), Value::str("Edited Alice")]
        );
    }
    let invalid = source.replace("editingProfile = false", "editingProfile = 0");
    let error = contract::compile(&invalid).unwrap_err();
    let line = invalid
        .lines()
        .position(|line| line.contains("derive profileName"))
        .unwrap()
        + 1;
    assert_eq!(error.id, "type-condition");
    assert_eq!(error.span.line as usize, line);
    // A derive starts the type fixpoint as `?`, so a ternary over one used to be
    // refused outright while the same expression written inline compiled. Naming the
    // type in the message defers the round, the way a binary operand already did.
    let ternary_over_derive = r#"component T
  state count = 0
  derive ready = count > 0
  derive shown = ready ? "open" : "closed"
  view
    main
      text shown testId="shown"
"#;
    contract::compile(ternary_over_derive).unwrap();
    let not_a_bool = ternary_over_derive.replace("ready = count > 0", "ready = count");
    let error = contract::compile(&not_a_bool).unwrap_err();
    assert_eq!(error.id, "type-condition");
    assert!(
        error.message.contains("given `number`"),
        "{}",
        error.message
    );
}

fn text_of(r: &Runner<Source>, id: &str) -> String {
    let k = r.kernel();
    let key = k.find_by_test_id(id)[0];
    k.node_by_key(key)
        .unwrap()
        .props
        .iter()
        .find_map(|(p, v)| match v {
            PropValue::Str(s) if p.name() == "text" => Some(s.to_string()),
            _ => None,
        })
        .unwrap()
}

fn view_of(r: &Runner<Source>, id: &str) -> u32 {
    let k = r.kernel();
    let key = k.find_by_test_id(id)[0];
    k.node_by_key(key).unwrap().id
}

#[test]
fn inserting_another_component_keeps_the_draft_with_its_owner() {
    let source = r#"component App
  view
    main
      Editor()
component Editor
  state note = ""
  action write
    note = "Piranesi"
  view
    column
      button "Write" press=write testId="write"
      text note testId="draft"
component Other
  state note = "Unrelated"
  view
    text note testId="other"
"#;
    let mut runner = Runner::boot(
        contract::compile(source).unwrap(),
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner
        .dispatch(view_of(&runner, "write"), Event::Press)
        .unwrap();
    let after = source.replace("      Editor()", "      Other()\n      Editor()");
    let runner = Runner::boot_carrying(
        contract::compile(&after).unwrap(),
        boxed(Stations),
        Kernel::with_monospace(),
        &runner.carry(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(
        (text_of(&runner, "draft"), text_of(&runner, "other")),
        ("Piranesi".into(), "Unrelated".into())
    );
}

#[test]
fn a_use_owns_its_state_and_a_row_owns_its_own_which_follows_its_key() {
    let plan = contract::compile(&corpus("instance.contract")).unwrap();
    let plan = contract::bake(plan, boxed(Stations)).unwrap();
    let slot = |base: &str| {
        plan.slots
            .iter()
            .map(|row| plan.str(row.name))
            .find(|name| name.starts_with(base))
            .unwrap()
            .to_owned()
    };
    let first_count = slot("n#");
    let hot = slot("hot#");
    let set_hot = plan
        .actions
        .iter()
        .map(|row| plan.str(row.name))
        .find(|name| name.starts_with("setHot#"))
        .unwrap()
        .to_owned();
    let mut r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // Two uses of Counter: two states, two derives, two actions.
    assert_eq!(text_of(&r, "count-text-a"), "a 0 0");
    let a = view_of(&r, "count-a");
    r.dispatch(a, Event::Press).unwrap();
    r.dispatch(a, Event::Press).unwrap();
    assert_eq!(text_of(&r, "count-text-a"), "a 2 4");
    assert_eq!(text_of(&r, "count-text-b"), "b 0 0");
    // A singleton's state is a root slot by its lifted name; carried by name.
    assert_eq!(r.slot(&first_count), Some(&Value::Number(2.0)));
    assert!(r.carry().slots.iter().any(|(n, _)| n == &first_count));
    // Rows: `label` initialized from the row item, then hover one while the
    // other is untouched.
    let mv = view_of(&r, "station-mv");
    r.dispatch(mv, Event::Hover(true)).unwrap();
    assert_eq!(text_of(&r, "name-mv"), "Mountain View !");
    assert_eq!(text_of(&r, "name-pa"), "Palo Alto");
    // A row slot is the row's: not a root slot, not carried.
    assert_eq!(r.slot(&hot), None);
    assert!(!r.carry().slots.iter().any(|(n, _)| n == &hot));
    // Reorder: the state followed the key.
    r.act("flip", vec![]).unwrap();
    assert_eq!(r.slot("order"), Some(&Value::str("desc")));
    assert_eq!(text_of(&r, "name-mv"), "Mountain View !");
    assert_eq!(text_of(&r, "name-pa"), "Palo Alto");
    let pa = view_of(&r, "station-pa");
    r.dispatch(pa, Event::Hover(true)).unwrap();
    r.dispatch(mv, Event::Hover(false)).unwrap();
    assert_eq!(text_of(&r, "name-mv"), "Mountain View");
    assert_eq!(text_of(&r, "name-pa"), "Palo Alto !");
    // A row action run with no row has nothing to write: a typed refusal,
    // and the kernel untouched.
    assert!(r.act(&set_hot, vec![Value::Bool(true)]).is_err());
    assert_eq!(text_of(&r, "name-mv"), "Mountain View");
}

#[test]
fn a_child_owns_its_resource_except_where_data_sizes_its_uses() {
    // One use, outside every region: one instance and one request
    // (LLP 1035.005.004 D1).
    let one = "shape S\n  id: string\ncomponent A\n  view\n    Row()\ncomponent Row\n  resource s = s() as shape S\n  view\n    text s.id\n";
    contract::compile(one).unwrap_or_else(|e| panic!("{e}"));
    // Under a `for` over data, the rows would ask a count of requests no
    // line states.
    let rows = "shape S\n  id: string\ncomponent A\n  state ids = [\"a\"]\n  view\n    for id in ids key=id\n      Row()\ncomponent Row\n  resource s = s() as shape S\n  view\n    text s.id\n";
    let e = contract::compile(rows).unwrap_err();
    assert_eq!(e.id, "type-child-resource");
    assert_eq!(e.span.line, 7);
    assert_eq!(e.message, "`Row` declares `resource s`, and this use is under a `for` over data (line 6): each row would ask `s` on its own, with nothing here saying how many. A component that owns requests is used where its instances are tabs, screens or `if` arms. For one request per row, declare it in `A` over the list, `resource rowS = s(x) for x in … key=…`, and pass each row its answer as a prop (docs/contract-for-agents.md, \"A feature's requests\")");
    // Through a wrapper component, and as a slot fill that the slot's
    // component repeats, the use is still a row's.
    let wrapped = rows.replace(
        "      Row()\n",
        "      Wrap()\ncomponent Wrap\n  view\n    Row()\n",
    );
    let e = contract::compile(&wrapped).unwrap_err();
    assert!(
        e.message.starts_with(
            "`Row` declares `resource s`, and this use is under a `for` over data (line 6)"
        ),
        "{e}"
    );
    let filled = "shape S\n  id: string\ncomponent A\n  view\n    Card()\n      Row()\ncomponent Card\n  slot\n  state ids = [\"a\"]\n  view\n    column\n      for id in ids key=id\n        children\ncomponent Row\n  resource s = s() as shape S\n  view\n    text s.id\n";
    let e = contract::compile(filled).unwrap_err();
    assert!(
        e.message.starts_with(
            "`Row` declares `resource s`, and this use is under a `for` over data (line 12)"
        ),
        "{e}"
    );
    // The repair it names compiles.
    let fixed = "shape S\n  id: string\ncomponent A\n  state ids = [\"a\"]\n  resource rowS = s(x) for x in ids key=x as shape S\n  view\n    column\n      for r in rowS key=r.id\n        Row(s=r)\ncomponent Row\n  props\n    s: S\n  view\n    text s.id\n";
    contract::compile(fixed).unwrap_or_else(|e| panic!("{e}"));
    // A child's own resource over a list is refused at its declaration.
    let listed = "shape S\n  id: string\ncomponent A\n  view\n    Row()\ncomponent Row\n  state ids = [\"a\"]\n  resource s = s(x) for x in ids key=x as shape S\n  view\n    text \"x\"\n";
    let e = contract::compile(listed).unwrap_err();
    assert_eq!(e.id, "type-child-resource");
    assert_eq!(e.message, "only the root, the root file's first component (`A`), may declare a resource over a list (`resource s = s(…) for …`, one request per element). Declare it in `A` (`resource rowS = s(…) for …`) and pass its answers down to `Row` as a prop (docs/contract-for-agents.md, \"A feature's requests\")");
}

#[test]
fn a_childs_state_may_not_start_from_its_own_request() {
    // The pattern shadows s. In the next state, id is closer to the resource
    // than deep and declared before other, even though it is read last.
    let src = "shape S\n  id: string\ncomponent A\n  view\n    Row()\ncomponent Row\n  resource s = s() as shape S\n  derive deep = id\n  derive id = s.id\n  derive other = s.id\n  state safe = match some(\"safe\") { case some(s) => s, case none => \"none\" }\n  state first = deep + other + id\n  view\n    text first\n";
    let e = contract::compile(src).unwrap_err();
    assert_eq!(e.id, "type-state-reads-request");
    assert!(
        e.message
            .starts_with("`state first` in `Row` reads `id`, which reads a resource"),
        "{}",
        e.message
    );
}

/// A child's state may not start from a prop that reads a request of a
/// component around it in the same region arm, or, like it, outside every
/// region: their states start together, before the requests (LLP
/// 1035.005.004 D2). One in an `if` of its own is another instance, and the
/// root's requests are asked before any child's state.
#[test]
fn a_childs_state_may_not_start_from_a_request_it_starts_with() {
    let app = |use_: &str, own: &str, grand: &str, value: &str| {
        format!("component A\n  state on = true\n  view\n    column\n{use_}\ncomponent Row\n  {own}\n  view\n    column\n{grand}\ncomponent Between\n  props\n    value: {value}\n  view\n    column\n      Field(value=value)\ncomponent Field\n  props\n    value: {value}\n  state first = value\n  view\n    text (first == value ? \"same\" : \"changed\")\n")
    };
    let (resource, mutation) = (
        "resource s = s() as shape string\n  derive shown = s",
        "mutation s as shape string\n  derive shown = s\n  action send\n    send s = s()",
    );
    let held = [
        "      Field(value=s)\n",
        "      Field(value=shown)\n",
        "      Between(value=s)\n",
    ];
    for use_ in ["      Row()\n", "      if on\n        Row()\n"] {
        for (held, (own, value, kind, seen)) in held.into_iter().flat_map(|h| {
            [
                (h, (resource, "string", "resource", "its placeholder")),
                (h, (mutation, "option<string>", "mutation", "`none`")),
            ]
        }) {
            let e = contract::compile(&app(use_, own, held, value)).unwrap_err();
            assert_eq!(e.id, "type-state-reads-request", "{e}");
            assert!(
                e.message.starts_with(&format!(
                    "`state first` in `Field` starts from a prop that reads the {kind} `s` of `Row`:"
                )) && e.message.contains(seen),
                "{}",
                e.message
            );
        }
        // In a region of its own, it is another instance.
        let waits = "      if not pending(s)\n        Field(value=shown)\n";
        contract::compile(&app(use_, resource, waits, "string")).unwrap_or_else(|e| panic!("{e}"));
    }
    let root = "component A\n  resource s = s() as shape string\n  view\n    Field(value=s)\ncomponent Field\n  props\n    value: string\n  state first = value\n  view\n    text first\n";
    contract::compile(root).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_child_owns_its_mutation_except_where_data_sizes_its_uses() {
    // In a screen: each instance sends on its own, and its `then` names its
    // own action, which takes its captured props (LLP 1035.005.004 D6).
    let screen = "routes nav\n  list \"/\"\n  book \"/book/:id\"\ncomponent A\n  state shown = \"\"\n  action show(s: string)\n    shown = s\n  view\n    column\n      for e in stack(nav) key=e.id\n        if e.name == \"book\"\n          Composer(id=e.params.id, done=show)\ncomponent Composer\n  props\n    id: string\n    done: action\n  mutation sent as shape string then ended\n  action send\n    send sent = save(id)\n  action ended\n    done(id)\n  view\n    button press=send\n      text (pending(sent) ? \"…\" : \"Send\")\n";
    let plan = contract::compile(screen).unwrap_or_else(|e| panic!("{e}"));
    let m = &plan.mutations[0];
    let owner = m.owner.expect("the arm's");
    assert_eq!(plan.slots[m.slot.0 as usize].owner, Some(owner));
    assert_eq!(m.then_args.len, 1, "the captured `id`");
    // Outside every region it is the root's, its slot late.
    let one = "component A\n  view\n    Composer()\ncomponent Composer\n  mutation sent as shape string\n  action send\n    send sent = save()\n  view\n    button press=send\n      text \"Send\"\n";
    let plan = contract::compile(one).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plan.mutations[0].owner, None);
    assert!(plan.slots[plan.mutations[0].slot.0 as usize].late);
    // Under a `for` over data, each row would send on its own.
    let rows = "component A\n  state ids = [\"a\"]\n  view\n    for id in ids key=id\n      Composer()\ncomponent Composer\n  mutation sent as shape string\n  view\n    text \"x\"\n";
    let e = contract::compile(rows).unwrap_err();
    assert_eq!(e.id, "type-child-resource");
    assert_eq!(e.message, "`Composer` declares `mutation sent`, and this use is under a `for` over data (line 4): each row would send `sent` and run its `then` on its own. A component that owns requests is used where its instances are tabs, screens or `if` arms. Declare the mutation in `A` (`mutation composerSent as shape …`) and pass each row an action that sends it (docs/contract-for-agents.md, \"A feature's requests\")");
    // Its `refreshes` names its own component's resources only.
    let theirs = "shape S\n  id: string\ncomponent A\n  resource s = s() as shape S\n  view\n    Composer()\ncomponent Composer\n  mutation sent as shape string refreshes s\n  view\n    text \"x\"\n";
    let e = contract::compile(theirs).unwrap_err();
    assert_eq!(e.id, "type-refreshes-not-resource", "{e}");
}

#[test]
fn a_child_owns_a_task_in_its_instance() {
    let src = "component App\n  state shown = true\n  view\n    column\n      if shown\n        Counter(step=2)\ncomponent Counter\n  props\n    step: number\n  state n = 0\n  task tick mount\n    every(10, bump)\n  action bump\n    n = n + step\n  view\n    text `${n}`\n";
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plan.timers.len(), 1);
    assert!(plan.timers[0].owner.is_some());
    assert_eq!(plan.timers[0].args.len, 1);
    let rows = src
        .replace("  state shown = true", "  state shown = [1, 2]")
        .replace("if shown", "for i in shown key=i");
    let error = contract::compile(&rows).unwrap_err();
    assert_eq!(error.id, "type-child-resource");
    assert!(error.message.contains("task tick"), "{error}");
    let virtualized = src.replace("    column", "    list virtualized=true height=100");
    assert_eq!(
        contract::compile(&virtualized).unwrap_err().id,
        "type-child-resource"
    );
}

#[test]
fn child_derives_resolve_in_either_order_without_capturing_the_parent() {
    let src = "component App\n  state a = 100\n  view\n    column\n      Forward()\n      Ordered()\ncomponent Forward\n  state n = 2\n  derive b = a * 2\n  derive a = n + 1\n  view\n    text `${a} ${b}` testId=\"forward\"\ncomponent Ordered\n  state n = 2\n  derive a = n + 1\n  derive b = a * 2\n  view\n    text `${a} ${b}` testId=\"ordered\"\n";
    let plan = contract::compile(src).unwrap();
    let r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&r, "forward"), "3 6");
    assert_eq!(text_of(&r, "ordered"), "3 6");

    let cycle = "component App\n  view\n    Cyclic()\ncomponent Cyclic\n  derive a = b\n  derive b = a\n  view\n    text a\n";
    assert_eq!(
        contract::compile(cycle).unwrap_err().id,
        "type-derive-cycle"
    );
}

#[test]
fn view_binders_do_not_capture_child_derives() {
    let component = r#"component Child
  state item = "state"
  state index = 9
  state items = ["a", "b"]
  state option = some("bound")
  derive label = `${item}!${index}`
  action change
    item = "next"
    index = 10
  view
    column
      text label testId="outside"
      for item, index in items key=item
        text label testId=`in-${item}-${index}`
      match option
        case some(item)
          text label testId=`match-${item}`
        case none
          text label testId="none"
      for label in items key=label
        text label testId=`direct-${label}`
      button "Change" press=change testId="change"
"#;
    for prefix in ["", "component App\n  view\n    Child()\n"] {
        let mut r = Runner::boot(
            contract::compile(&format!("{prefix}{component}")).unwrap(),
            boxed(Stations),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for expected in ["state!9", "next!10"] {
            let ids = ["outside", "in-a-0", "in-b-1", "match-bound"];
            assert_eq!(ids.map(|id| text_of(&r, id)), [expected; 4], "{prefix}");
            assert_eq!(text_of(&r, "direct-a"), "a");
            assert_eq!(text_of(&r, "direct-b"), "b");
            r.dispatch(view_of(&r, "change"), Event::Press).unwrap();
        }
    }
}

#[test]
fn a_derive_that_reads_a_refused_one_is_not_called_a_cycle() {
    let src = "component App\n  state text = \"1\"\n  derive bill = Number(text)\n  derive tip = bill / 10\n  derive total = bill + tip\n  view\n    text `${total}`\n";
    let Err(errors) =
        contract::compile_path_source_all(std::path::Path::new("app.contract"), src, false)
    else {
        panic!("`Number` compiled");
    };
    let all: Vec<_> = errors.iter().map(|e| e.id.to_string()).collect();
    assert_eq!(all, ["type-refused-idiom"]);
}

#[test]
fn a_row_initializer_must_conform_before_the_row_is_published() {
    let plan = contract::compile(&corpus("instance.contract")).unwrap();
    let slot = plan
        .slots
        .iter()
        .position(|slot| {
            slot.owner.is_some() && plan.types[slot.ty.0 as usize].kind == TypeKind::Bool
        })
        .unwrap();
    let name = plan.str(plan.slots[slot].name).to_string();
    let mut b = PlanBuilder::from_plan(plan);
    let wrong = b.constant(&Value::str("not a bool"));
    b.set_slot_init(SlotsId(slot as u32), wrong);
    let malformed = b.finish().unwrap();

    let error = Runner::boot(
        malformed,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .err()
    .unwrap();
    assert!(matches!(error, RunnerError::SlotType { slot } if slot == name));
}

#[test]
fn an_action_parameter_shadows_a_same_named_child_prop() {
    let src = "component App\n  view\n    Capture(value=\"prop\")\ncomponent Capture\n  props\n    value: string\n  state seen = \"\"\n  action capture(value: string)\n    seen = value\n  view\n    column\n      input value=seen change=capture testId=\"capture-input\"\n      text seen testId=\"capture-result\"\n";
    let plan = contract::compile(src).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let input = view_of(&r, "capture-input");
    r.dispatch(input, Event::Change("payload".into())).unwrap();
    assert_eq!(text_of(&r, "capture-result"), "payload");
}

#[test]
fn nested_row_actions_use_lexical_items_even_when_a_root_name_collides() {
    let src = "shape Station\n  id: string\n  name: string\ncomponent App\n  state item = \"root collision\"\n  state visible = true\n  resource stations = stations(\"asc\") as shape Station[]\n  view\n    column\n      for outer in stations key=outer.id\n        for item in stations key=item.id\n          if visible\n            ScopedRow(outer=outer, item=item)\ncomponent ScopedRow\n  props\n    outer: Station\n    item: Station\n  state selected = item.name\n  state result = \"\"\n  action choose\n    result = `${outer.name}/${item.name}`\n  view\n    column\n      text selected testId=`selected-${outer.id}-${item.id}`\n      button \"choose\" press=choose testId=`choose-${outer.id}-${item.id}`\n      text result testId=`result-${outer.id}-${item.id}`\n";
    let plan = contract::compile(src).unwrap();
    let plan = contract::bake(plan, boxed(Stations)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&r, "selected-mv-pa"), "Palo Alto");
    assert_listener_lookup(&r);
    let choose = view_of(&r, "choose-mv-pa");
    r.dispatch(choose, Event::Press).unwrap();
    assert_eq!(text_of(&r, "result-mv-pa"), "Mountain View/Palo Alto");
    assert_eq!(r.slot("item"), Some(&Value::str("root collision")));
}

fn assert_listener_lookup<D: DataSource>(runner: &Runner<D>) {
    let listeners = runner.handlers();
    let mut pending = runner.roots();
    while let Some(view) = pending.pop() {
        assert_eq!(
            runner.handlers_of(view),
            listeners.get(&view).cloned().unwrap_or_default()
        );
        pending.extend(runner.kernel().node(view).unwrap().children());
    }
    assert!(runner.handlers_of(u32::MAX).is_empty());
}

#[test]
fn numeric_keys_keep_identity_and_listener_catalog_follows_topology() {
    struct Keys;
    impl DataSource for Keys {
        fn query(&mut self, _: &str, args: &[Value]) -> Result<Value, DataError> {
            let keys = if args == [Value::Bool(true)] {
                vec![2.0, -0.0, 1.0]
            } else {
                vec![0.0, 1.0, 2.0]
            };
            Ok(Value::list(keys.into_iter().map(Value::Number).collect()))
        }
    }
    let source = r#"component App
  state reverse = false
  state shown = true
  resource keys = keys(reverse) as shape number[]
  action flip
    reverse = !reverse
  action toggle
    shown = !shown
  view
    column testId="root"
      if shown
        for item in keys key=item
          button press=flip testId=`key-${item}`
            text `${item}`
      else
        button "empty" press=toggle testId="empty"
"#;
    let plan = contract::compile(source).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(Keys),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let before = runner.kernel().find_by_test_id("key-0")[0];
    let receipt = runner.act("flip", vec![]).unwrap();
    assert!(receipt.created.is_empty() && receipt.destroyed.is_empty());
    assert_eq!(runner.kernel().find_by_test_id("key-0")[0], before);
    let listeners = runner.handlers();
    assert_eq!(listeners.len(), 3);
    assert_listener_lookup(&runner);
    let root = runner.roots()[0];
    let old_order = runner.kernel().node(root).unwrap().children();
    let receipt = runner.act("toggle", vec![]).unwrap();
    assert_eq!(receipt.destroyed.len(), 6);
    assert_eq!(receipt.created.len(), 2);
    let new_listeners = runner.handlers();
    assert_eq!(new_listeners.len(), 1);
    assert_listener_lookup(&runner);
    assert!(listeners
        .keys()
        .all(|id| runner.handlers_of(*id).is_empty()));
    assert!(listeners.keys().all(|id| !new_listeners.contains_key(id)));
    assert!(old_order
        .iter()
        .all(|id| runner.kernel().node(*id).is_none()));
    assert_eq!(runner.kernel().node(root).unwrap().children().len(), 1);
    runner.act("toggle", vec![]).unwrap();
    assert_eq!(runner.handlers().len(), 3);
    assert_listener_lookup(&runner);
    assert_ne!(runner.kernel().find_by_test_id("key-0")[0], before);
}

#[test]
fn targeted_tree_is_the_same_live_subtree_and_keeps_first_preorder_matching() {
    let source = r#"component App
  state shown = true
  action toggle
    shown = !shown
  view
    column testId="root"
      if shown
        column testId="branch"
          button "first" press=toggle testId="repeated"
          column
            text "nested" testId="nested"
          button "second" press=toggle testId="repeated"
      else
        text "gone" testId="replacement"
      text "other sibling" testId="other"
"#;
    let mut runner = Runner::boot(
        contract::compile(source).unwrap(),
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let ask = |runner: &Runner<Source>, target: serde_json::Value| -> serde_json::Value {
        serde_json::from_str(&exact_runner::agent::handle(
            runner,
            &serde_json::json!({"op":"tree", "target":target}).to_string(),
        ))
        .unwrap()
    };
    let full: serde_json::Value =
        serde_json::from_str(&exact_runner::agent::tree(&runner)).unwrap();
    let nodes = full["nodes"].as_array().unwrap();
    for (start, node) in nodes.iter().enumerate() {
        let depth = node["depth"].as_u64().unwrap();
        let end = start
            + 1
            + nodes[start + 1..]
                .iter()
                .take_while(|child| child["depth"].as_u64().unwrap() > depth)
                .count();
        let scoped = ask(&runner, node["id"].clone());
        assert_eq!(scoped["nodes"].as_array().unwrap(), &nodes[start..end]);
        assert_eq!(scoped["roots"], serde_json::json!([node["id"]]));
        for tag in ["epoch", "incarnation", "clock"] {
            assert_eq!(scoped[tag], full[tag]);
        }
        for shallow in [false, true] {
            let request = serde_json::json!({"op":"tree", "target":node["id"], "shallow":shallow});
            let reply: serde_json::Value =
                serde_json::from_str(&exact_runner::agent::handle(&runner, &request.to_string()))
                    .unwrap();
            let mut expected = scoped.clone();
            if shallow {
                expected["nodes"] = serde_json::json!([node]);
            }
            assert_eq!(reply, expected);
        }
    }
    let first = nodes
        .iter()
        .find(|n| n["props"]["testId"] == "repeated")
        .unwrap();
    assert_eq!(
        ask(&runner, "repeated".into())["nodes"],
        ask(&runner, first["id"].clone())["nodes"]
    );
    let shallow: serde_json::Value = serde_json::from_str(&exact_runner::agent::handle(
        &runner,
        r#"{"op":"tree","target":"repeated","shallow":true}"#,
    ))
    .unwrap();
    assert_eq!(shallow["nodes"], serde_json::json!([first]));
    assert!(
        exact_runner::agent::handle(&runner, r#"{"op":"tree","shallow":true}"#)
            .contains("shallow tree needs a target")
    );
    for bad in [
        serde_json::json!(1),
        serde_json::json!("true"),
        serde_json::Value::Null,
    ] {
        let request = serde_json::json!({"op":"tree", "target":"root", "shallow":bad});
        assert!(exact_runner::agent::handle(&runner, &request.to_string())
            .contains("tree shallow must be a boolean"));
    }
    let branch = ask(&runner, "branch".into());
    assert!(branch["nodes"].as_array().unwrap().len() > 1);
    assert!(branch["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|n| n["props"]["testId"] != "other"));
    for bad in [
        serde_json::json!(-1),
        serde_json::json!(1.5),
        serde_json::json!(4294967296u64),
        serde_json::json!(true),
        serde_json::Value::Null,
        serde_json::json!([]),
    ] {
        assert_eq!(
            ask(&runner, bad)["error"],
            "tree target must be a view id or testId"
        );
    }
    runner.act("toggle", vec![]).unwrap();
    for target in ["branch".into(), first["id"].clone()] {
        let request = serde_json::json!({"op":"tree", "target":target, "shallow":true});
        assert!(
            exact_runner::agent::handle(&runner, &request.to_string()).contains("no view matches")
        );
    }
    assert!(ask(&runner, "branch".into())["error"]
        .as_str()
        .unwrap()
        .contains("no view matches"));
    assert!(ask(&runner, first["id"].clone())["error"]
        .as_str()
        .unwrap()
        .contains("no view matches"));
    assert_eq!(
        ask(&runner, "replacement".into())["nodes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn targeted_tree_uses_current_attachment_and_root_order() {
    use exact_kernel::{NodeType, Op, PropId};
    let mut runner = Runner::boot(
        contract::compile("component App\n  view\n    column testId=\"root\"\n      column testId=\"branch\"\n        text \"leaf\" testId=\"leaf\"\n").unwrap(),
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    ).unwrap();
    let ask = |runner: &Runner<Source>, target: serde_json::Value| -> serde_json::Value {
        let response: serde_json::Value = serde_json::from_str(&exact_runner::agent::handle(
            runner,
            &serde_json::json!({"op":"tree", "target":target}).to_string(),
        ))
        .unwrap();
        let shallow: serde_json::Value = serde_json::from_str(&exact_runner::agent::handle(
            runner,
            &serde_json::json!({"op":"tree", "target":target, "shallow":true}).to_string(),
        ))
        .unwrap();
        let mut expected = response.clone();
        if let Some(nodes) = expected
            .get_mut("nodes")
            .and_then(serde_json::Value::as_array_mut)
        {
            nodes.truncate(1);
        }
        assert_eq!(shallow, expected);
        response
    };
    let root = runner.roots()[0];
    let branch = ask(&runner, "branch".into())["roots"][0].as_u64().unwrap() as u32;
    let leaf = ask(&runner, "leaf".into())["roots"][0].as_u64().unwrap() as u32;
    runner
        .kernel_mut()
        .apply(
            0,
            100,
            &[
                Op::CreateView {
                    id: 9000,
                    node_type: NodeType::Text,
                },
                Op::SetProp {
                    id: 9000,
                    prop: PropId::TestId,
                    value: "leaf".into(),
                },
            ],
        )
        .unwrap();
    assert_eq!(
        ask(&runner, "leaf".into())["roots"],
        serde_json::json!([leaf])
    );
    let matches = |runner: &Runner<Source>| {
        assert_eq!(
            runner.kernel().find_first_by_test_id("leaf"),
            runner.kernel().find_by_test_id("leaf").first().copied()
        );
        runner
            .kernel()
            .find_by_test_id("leaf")
            .into_iter()
            .map(|key| runner.kernel().node_by_key(key).unwrap().id)
            .collect::<Vec<_>>()
    };
    assert_eq!(matches(&runner), vec![leaf, 9000]);
    assert!(ask(&runner, 9000.into())["error"].is_string());
    runner
        .kernel_mut()
        .apply(
            0,
            101,
            &[Op::SetChildren {
                id: root,
                children: vec![],
            }],
        )
        .unwrap();
    // A live selector can refer to an unattached node or an unattached subtree.
    assert_eq!(matches(&runner), vec![leaf, 9000]);
    for target in [
        serde_json::json!(leaf),
        serde_json::json!(branch),
        "leaf".into(),
        "branch".into(),
    ] {
        assert!(ask(&runner, target)["error"].is_string());
    }
    assert_eq!(
        ask(&runner, "root".into())["nodes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    runner
        .kernel_mut()
        .apply(
            0,
            102,
            &[Op::AttachRoot { id: 9000 }, Op::AttachRoot { id: branch }],
        )
        .unwrap();
    // The later allocation was attached first: root order wins over slot order.
    assert_eq!(
        ask(&runner, "leaf".into())["roots"],
        serde_json::json!([9000])
    );
    assert_eq!(matches(&runner), vec![9000, leaf]);
    assert_eq!(ask(&runner, 9000.into())["nodes"][0]["depth"], 0);
    let reattached = ask(&runner, leaf.into());
    assert_eq!(reattached["nodes"][0]["depth"], 1);
    assert_eq!(reattached["nodes"][0]["parent"], branch);
    runner
        .kernel_mut()
        .apply(0, 103, &[Op::DestroyView { id: 9000 }])
        .unwrap();
    assert_eq!(
        ask(&runner, "leaf".into())["roots"],
        serde_json::json!([leaf])
    );
}

#[test]
fn child_derives_keep_each_actions_captures_and_parameter_shadowing() {
    let src = r#"
component App
  state a = 100
  view
    column
      Child(a=2)
      Child(a=a)
component Child
  props
    a: number
  state n = 0
  derive b = c * 2
  derive c = a + n
  action add(a: number)
    n = b + a
  action step
    n = b
  view
    column
      text `${b}` testId=`value-${a}`
      button "Add" press=add(7) testId=`add-${a}`
      button "Step" press=step testId=`step-${a}`
"#;
    let mut r = Runner::boot(
        contract::compile(src).unwrap(),
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&r, "value-2"), "4");
    assert_eq!(text_of(&r, "value-100"), "200");
    let add = view_of(&r, "add-2");
    r.dispatch(add, Event::Press).unwrap();
    assert_eq!(text_of(&r, "value-2"), "26");
    assert_eq!(text_of(&r, "value-100"), "200");
    let step = view_of(&r, "step-2");
    r.dispatch(step, Event::Press).unwrap();
    assert_eq!(text_of(&r, "value-2"), "56");
    let other = view_of(&r, "step-100");
    r.dispatch(other, Event::Press).unwrap();
    assert_eq!(text_of(&r, "value-100"), "600");
    assert_eq!(text_of(&r, "value-2"), "56");
}

#[test]
fn a_row_owned_state_reaches_the_rows_of_the_uses_own_each() {
    // A use inside a `for` row owns its state on that row; the rows of the
    // use's own `for` (or list) read it through their frames, so a write
    // revisits them. The other row's use keeps its own value.
    for list in [
        "column",
        "list virtualized=true height=400 estimated-item-height=40",
    ] {
        let src = format!("shape Station\n  id: string\n  name: string\ncomponent App\n  resource stations = stations(\"asc\") as shape Station[]\n  view\n    column\n      for outer in stations key=outer.id\n        Rows(outer=outer, items=stations)\ncomponent Rows\n  props\n    outer: Station\n    items: Station[]\n  state on = false\n  action flip\n    on = not on\n  view\n    column\n      button \"flip\" press=flip testId=`flip-${{outer.id}}`\n      {list}\n        for item in items key=item.id\n          text (on ? \"on\" : \"off\") height=40 testId=`row-${{outer.id}}-${{item.id}}`\n");
        let mut r = Runner::boot(
            contract::compile(&src).unwrap(),
            boxed(Stations),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(text_of(&r, "row-mv-pa"), "off", "{list}");
        r.dispatch(view_of(&r, "flip-mv"), Event::Press).unwrap();
        assert_eq!(text_of(&r, "row-mv-mv"), "on", "{list}");
        assert_eq!(text_of(&r, "row-mv-pa"), "on", "{list}");
        assert_eq!(text_of(&r, "row-pa-pa"), "off", "{list}");
    }
}

/// LLP 1088 D6's two compiler repros, by one ordered pass and not its
/// (deferred) fixed point: a row's state is typed from its initializer
/// before the derives that read it (shop F3), and a `for` over a list a
/// later write types (`state items = []`) no longer stops the row scopes
/// the other rows' state is typed in.
#[test]
fn a_rows_state_types_before_its_derives_and_an_untyped_list_waits() {
    let shop = "shape Item\n  name: string\n  images: string[]\nshape Product\n  id: string\n  items: Item[]\ncomponent App\n  resource products = loadProducts() as shape Product[]\n  view\n    column\n      for p in products key=p.id\n        Child(b=p)\ncomponent Child\n  props\n    b: Product\n  state pick = 0\n  derive chosen = b.items.at(pick)\n  derive images = match chosen { case some(i) => i.images, case none => [] }\n  view\n    column\n      for img, i in images key=img\n        text `${i} of ${images.length}`\n";
    let nested = "shape Item\n  id: string\n  images: string[]\ncomponent App\n  state items = []\n  action load(v: Item[])\n    items = v\n  view\n    column\n      for i in items key=i.id\n        for image in i.images key=image\n          text image\n";
    let replace = "shape Item\n  id: string\n  images: string[]\ncomponent App\n  resource sourceItems = loadItems() as shape Item[]\n  state items = []\n  action replaceItems(v)\n    items = v\n  view\n    column\n      button \"go\" press=replaceItems(sourceItems)\n      for i in items key=i.id\n        Row(item=i)\ncomponent Row\n  props\n    item: Item\n  state open = false\n  view\n    for image in item.images key=image\n      text image\n";
    for src in [shop, nested, replace] {
        let plan = contract::compile(src);
        assert!(plan.is_ok(), "{src}\n{plan:?}");
    }
    // What that pass cannot grow: a derive of itself and an action handed
    // itself are still refused, once, as before (Astra's r3 review). A
    // derive that wraps itself in `some` is refused at its second option
    // (LLP 1090 D2) before it can grow.
    for (src, id) in [
        (
            "component App\n  derive d = d\n  view\n    text \"a\"\n",
            "type-derive-cycle",
        ),
        (
            "component App\n  derive d = some(d)\n  view\n    text \"a\"\n",
            "type-option-option",
        ),
        (
            "component App\n  state n = 0\n  action a(p, q)\n    n = 1\n  view\n    button \"x\" press=a(a, a)\n",
            "type-cannot-infer",
        ),
    ] {
        let e = contract::compile(src).unwrap_err();
        assert_eq!(e.id, id, "{e}");
    }
}
