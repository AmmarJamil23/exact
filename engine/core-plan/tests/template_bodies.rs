//! A forest lowers each distinct binding body once and shares it among equal bindings.
use exact_core_link::{admit, boot};
use exact_plan::{ActionsId, Code, Opcode, Plan};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
thread_local! {
    /// Allocations, and the bytes they hold now.
    static COUNT: Cell<(usize, isize)> = const { Cell::new((0, 0)) };
}
fn charge(calls: usize, size: isize) {
    let _ = COUNT.try_with(|c| {
        let (n, bytes) = c.get();
        c.set((n + calls, bytes + size));
    });
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(1, layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        charge(0, -(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        charge(1, size as isize - layout.size() as isize);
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
    let p = compile(&source(ROWS, false, false));
    let mut s = start(&p).unwrap();
    assert_eq!(visible(&s), ["a", "b", "c", "hidden"]);
    s.action(ActionsId(0), &[]).unwrap();
    let rows = visible(&s);
    let expected = ["c", "a"]
        .into_iter()
        .map(String::from)
        .chain((0..ROWS).map(|i| (i % 4).to_string()))
        .collect::<Vec<_>>();
    assert_eq!(rows, expected);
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

/// Count through the first mount, when the forest retains the shared steps.
fn first_mount_cost(distinct: bool, dynamic: bool) -> (f64, f64) {
    let at = |rows| {
        let p = compile(&source(rows, distinct, dynamic));
        COUNT.with(|c| c.set((0, 0)));
        let mut s = start(&p).unwrap();
        s.action(ActionsId(0), &[]).unwrap();
        let cost = COUNT.with(Cell::get);
        drop(s);
        cost
    };
    let ((small, small_held), (large, large_held)) = (at(ROWS / 2), at(ROWS));
    let rows = (ROWS / 2) as f64;
    (
        (large - small) as f64 / rows,
        (large_held - small_held) as f64 / rows,
    )
}

#[test]
fn a_row_of_equal_bindings_lowers_no_body() {
    let (equal, equal_held) = first_mount_cost(false, true);
    let (distinct, distinct_held) = first_mount_cost(true, true);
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
    let (equal, equal_held) = first_mount_cost(false, false);
    let (distinct, distinct_held) = first_mount_cost(true, false);
    // A new string can add pool data, but no separate allocation or pair of steps per row.
    assert!((distinct - equal).abs() < 0.1, "{distinct} against {equal}");
    let pair = 2 * std::mem::size_of::<exact_core_eval::Step>();
    assert!(
        distinct_held - equal_held < pair as f64,
        "{distinct_held} against {equal_held}"
    );
}
