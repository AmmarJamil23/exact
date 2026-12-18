//! A forest lowers each distinct binding body once and shares it among equal bindings.
use exact_core_eval::{lower, Step};
use exact_core_link::{admit, boot};
use exact_plan::{ActionsId, Code, Opcode, Plan};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

struct Counting;
thread_local! {
    /// Allocation calls, live blocks and live bytes.
    static COUNT: Cell<(usize, isize, isize)> = const { Cell::new((0, 0, 0)) };
}
fn charge(calls: usize, blocks: isize, size: isize) {
    let _ = COUNT.try_with(|c| {
        let (n, live, bytes) = c.get();
        c.set((n + calls, live + blocks, bytes + size));
    });
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(1, 1, layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        charge(0, -1, -(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        charge(1, 0, size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, size) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

const ROWS: usize = 2000;

/// A document of `rows` rows in a branch, and a keyed list beside it. A row's text is one
/// of four when `distinct` is false.
fn source(rows: usize, distinct: bool, dynamic: bool) -> String {
    let mut s = String::from(
        "component App:\n  state visible = false\n  state items = [\"a\", \"b\", \"c\"]\n  action show:\n    visible = true\n    items = [\"c\", \"a\"]\n  view:\n    view:\n      for item in items key=item:\n        text item testId=\"item\"\n      if visible:\n",
    );
    for i in 0..rows {
        let value = if distinct { i } else { i % 4 };
        if dynamic {
            s.push_str(&format!(
                "        text (visible ? \"{value}\" : \"hidden\") testId=(visible ? \"row-{value}\" : \"row\")\n"
            ));
        } else {
            s.push_str(&format!("        text \"{value}\" testId=\"row\"\n"));
        }
    }
    s.push_str("      else:\n        text \"hidden\" testId=\"row\"\n");
    s
}
fn compile(source: &str) -> Plan {
    let p = contract::compile(source).unwrap();
    let p = Plan::decode(&p.encode()).unwrap();
    assert!(admit(&p).unwrap().missing.is_empty());
    p
}
fn visible(s: &exact_core_plan::Session) -> Vec<String> {
    let scene = s.reader();
    let order = scene.child_order(scene.node_at(0).unwrap().id);
    (0..order.len())
        .map(|i| {
            scene
                .get(order.get(i).unwrap())
                .unwrap()
                .text
                .try_string()
                .unwrap()
        })
        .collect()
}
fn start(p: &Plan) -> Result<exact_core_plan::Session, String> {
    boot(p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
}

#[test]
fn shared_bodies_render_every_row_in_order_through_regions() {
    for distinct in [false, true] {
        let p = compile(&source(ROWS, distinct, false));
        let mut s = start(&p).unwrap();
        assert_eq!(visible(&s), ["a", "b", "c", "hidden"]);
        s.action(ActionsId(0), &[]).unwrap();
        let expected = ["c", "a"]
            .into_iter()
            .map(String::from)
            .chain((0..ROWS).map(|i| (if distinct { i } else { i % 4 }).to_string()))
            .collect::<Vec<_>>();
        assert_eq!(visible(&s), expected);
    }
}

#[test]
fn a_malformed_shared_body_is_refused_at_boot() {
    let mut p = compile(&source(8, false, false));
    assert!(start(&p).is_ok());
    let offset = p.code.len() as u32;
    p.code.to_mut().extend([0xff, Opcode::Return as u8]);
    let bindings = p.bindings.iter().collect::<Vec<_>>();
    let last = p.code(bindings[bindings.len() - 1].expr).to_vec();
    let shared = (0..bindings.len())
        .filter(|&i| p.code(bindings[i].expr) == last)
        .collect::<Vec<_>>();
    assert!(shared.len() > 1, "equal bindings share their bytes");
    for i in shared {
        p.bindings.to_mut()[i].expr = Code { offset, len: 2 };
    }
    assert!(start(&p).is_err());
}

fn row_cost(distinct: bool, dynamic: bool, mount: bool) -> (f64, f64, f64) {
    let at = |rows| {
        let p = compile(&source(rows, distinct, dynamic));
        COUNT.with(|c| c.set((0, 0, 0)));
        let mut s = start(&p).unwrap();
        if mount {
            s.action(ActionsId(0), &[]).unwrap();
        }
        let cost = COUNT.with(Cell::get);
        drop(s);
        cost
    };
    let ((small, small_live, small_held), (large, large_live, large_held)) =
        (at(ROWS / 2), at(ROWS));
    let rows = (ROWS / 2) as f64;
    (
        (large - small) as f64 / rows,
        (large_live - small_live) as f64 / rows,
        (large_held - small_held) as f64 / rows,
    )
}

#[test]
fn a_row_of_equal_bindings_lowers_no_body() {
    let (equal, _, equal_held) = row_cost(false, true, true);
    let (distinct, _, distinct_held) = row_cost(true, true, true);
    println!(
        "per row: equal {equal:.2} allocations, {equal_held:.0} bytes held; \
         distinct {distinct:.2} allocations, {distinct_held:.0} bytes held"
    );
    // Both computed bindings share their lowered programs across rows with the same value.
    assert!(distinct - equal >= 2.0, "{distinct} against {equal}");
    assert!(
        distinct_held - equal_held >= 48.0,
        "{distinct_held} against {equal_held}"
    );
}

#[test]
fn distinct_literals_share_the_same_instruction_pair() {
    let (_, equal, equal_held) = row_cost(false, false, true);
    let (_, distinct, distinct_held) = row_cost(true, false, true);
    // Each distinct literal is validated once. Its temporary steps must leave no live block
    // or extra instruction pair per row after the first mount.
    assert!((distinct - equal).abs() < 0.1, "{distinct} against {equal}");
    let pair = 2 * std::mem::size_of::<exact_core_eval::Step>();
    assert!(
        distinct_held - equal_held < pair as f64,
        "{distinct_held} against {equal_held}"
    );
}

#[test]
fn flat_tables_bound_boot_cost_for_repeated_and_distinct_text() {
    let (equal, _, equal_held) = row_cost(false, false, false);
    let (distinct, _, distinct_held) = row_cost(true, false, false);
    println!(
        "per row: equal {equal:.2} allocations, {equal_held:.0} bytes held; \
         distinct {distinct:.2} allocations, {distinct_held:.0} bytes held"
    );
    assert!(equal < 12.0, "{equal} allocations per repeated row");
    assert!(equal_held < 180.0 && distinct_held < 180.0);
}

fn is_direct_literal(bytes: &[u8]) -> bool {
    const RET: u8 = Opcode::Return as u8;
    const STR: u8 = Opcode::Str as u8;
    const NUM: u8 = Opcode::Number as u8;
    const BOOL: u8 = Opcode::Bool as u8;
    const UNIT: u8 = Opcode::Unit as u8;
    const NONE: u8 = Opcode::None as u8;
    matches!(
        *bytes,
        [STR, _, _, _, _, RET]
            | [NUM, _, _, _, _, _, _, _, _, RET]
            | [BOOL, _, RET]
            | [UNIT, RET]
            | [NONE, RET]
    )
}

fn check_lowering(p: &Plan) {
    use exact_core_regions::template::Forest;
    struct FixedScope(Vec<exact_plan::Value>);
    impl exact_core_eval::Scope for FixedScope {
        fn slot(
            &mut self,
            id: exact_plan::SlotsId,
            _: usize,
        ) -> Result<exact_plan::Value, exact_core_eval::Trap> {
            Ok(self.0[id.0 as usize].clone())
        }
        fn executable(&self, _: u32) -> Option<std::rc::Rc<[Step]>> {
            None
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            None
        }
    }
    thread_local! {
        static CALLS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    }
    fn counted(wire: &[u8]) -> Result<Vec<Step>, String> {
        CALLS.with_borrow_mut(|calls| calls.push(wire.to_vec()));
        lower(wire)
    }
    let mut expected = BTreeSet::new();
    for binding in p.bindings.iter() {
        let bytes = p.code(binding.expr);
        if !is_direct_literal(bytes) {
            expected.insert(bytes);
        }
    }
    for region in &p.regions {
        let subject = p.code(region.subject);
        if !is_direct_literal(subject) {
            expected.insert(subject);
        }
        if region.kind == exact_plan::RegionKind::Each {
            let key = p.code(region.key);
            if !is_direct_literal(key) {
                expected.insert(key);
            }
        }
    }
    for arg in &p.args {
        let bytes = p.code(arg.expr);
        if !is_direct_literal(bytes) {
            expected.insert(bytes);
        }
    }
    for slot in &p.slots {
        if slot.owner.is_some() {
            let bytes = p.code(slot.init);
            if !is_direct_literal(bytes) {
                expected.insert(bytes);
            }
        }
    }
    let lowered = (exact_core_plan::REGIONS.lower)(p, counted, None, None, None).unwrap();
    assert!(
        CALLS.take().is_empty(),
        "lower_forest defers bytecode lowering until first mount"
    );
    let forest = lowered.downcast_ref::<Forest>().unwrap();
    let slots: Vec<_> = p
        .slots
        .iter()
        .map(|s| match p.str(s.name) {
            "visible" => exact_plan::Value::Bool(true),
            "items" => exact_plan::Value::List(
                vec![exact_plan::Value::str("a"), exact_plan::Value::str("b")].into(),
            ),
            _ => exact_plan::Value::str("two"),
        })
        .collect();
    let mut scope = FixedScope(slots);
    let mut live = Default::default();
    let (_, next) = forest
        .render(p, &mut scope, &live, &Default::default(), &mut None)
        .unwrap();
    live = next;
    let mut calls = CALLS.take();
    println!(
        "{} lower calls for {} distinct non-literal bodies",
        calls.len(),
        expected.len()
    );
    assert_eq!(calls.len(), expected.len());
    calls.sort_unstable();
    assert_eq!(calls, expected.into_iter().collect::<Vec<_>>());
    // Re-rendering reuses every cached lowered body without lowering again.
    forest
        .render(p, &mut scope, &live, &Default::default(), &mut None)
        .unwrap();
    assert!(CALLS.take().is_empty());
}

#[test]
fn repeated_rows_lower_each_distinct_body_once() {
    let mut p = compile(&source(ROWS, false, true));
    check_lowering(&p);
    // One repeated dynamic binding has a separate wire range with identical contents.
    let i = p
        .bindings
        .iter()
        .enumerate()
        .rev()
        .find_map(|(idx, b)| (!is_direct_literal(p.code(b.expr))).then_some(idx))
        .unwrap();
    let code = p.binding(exact_plan::BindingsId(i as u32)).expr;
    let bytes = p.code(code).to_vec();
    let offset = p.code.len() as u32;
    p.code.to_mut().extend(bytes);
    p.bindings.to_mut()[i].expr.offset = offset;
    check_lowering(&p);
}

#[test]
fn arguments_and_initializers_share_bodies_with_bindings() {
    let p = contract::compile_at_tier(
        r#"component App:
  state shared = "two"
  view:
    view:
      if true:
        text shared testId=shared
        Label(value=shared)
        Label(value=(shared + "!"))
        Label(value=(shared + "!"))
component Label(value: string):
  state local = value
  view:
    text value testId=local
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(p.component_uses.len(), 3);
    assert!(p.slots.iter().any(|s| s.owner.is_some()));
    check_lowering(&p);
}
