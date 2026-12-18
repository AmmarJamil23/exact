//! Event arguments and action bodies are checked at boot and kept only once they run.
use exact_core_eval::{lower, Step};
use exact_core_regions::mounted::Bodies;
use exact_plan::{Code, Opcode, Plan};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

// Per thread, so the other tests of this binary do not count.
thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
    static LIVE: Cell<isize> = const { Cell::new(0) };
}
fn count(calls: usize, live: isize) {
    CALLS.with(|c| c.set(c.get() + calls));
    LIVE.with(|c| c.set(c.get() + live));
}
fn counted() -> (usize, isize) {
    (CALLS.with(Cell::get), LIVE.with(Cell::get))
}

struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(1, l.size() as isize);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count(0, -(l.size() as isize));
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        count(1, size as isize - l.size() as isize);
        unsafe { System.realloc(p, l, size) }
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;

/// `n` returning a number, after `k` dropped strings: `k * 2 + 2` steps.
fn body(n: u32, k: u32) -> Vec<u8> {
    let mut b = Vec::new();
    for _ in 0..k {
        b.push(Opcode::Str as u8);
        b.extend(0u32.to_le_bytes());
        b.push(Opcode::Pop as u8);
    }
    b.push(Opcode::Number as u8);
    b.extend(f64::from(n).to_bits().to_le_bytes());
    b.push(Opcode::Return as u8);
    b
}

fn same(a: &[Step], b: &[Step]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.pc == b.pc && a.operand == b.operand)
}

fn pack(bodies: &[Vec<u8>]) -> (Plan, Vec<Code>) {
    let mut bytes = Vec::new();
    let mut codes = Vec::with_capacity(bodies.len());
    for b in bodies {
        let offset = bytes.len() as u32;
        bytes.extend_from_slice(b);
        codes.push(Code {
            offset,
            len: b.len() as u32,
        });
    }
    let mut plan = Plan::default();
    plan.code = bytes.into();
    (plan, codes)
}

#[test]
fn a_body_is_kept_only_after_its_first_use_and_then_reused() {
    let code: Vec<_> = (0..1000).map(|i| body(i, i % 7)).collect();
    let (plan, ranges) = pack(&code);
    let live = counted().1;
    let bodies = Bodies::new(&plan, lower, ranges.iter().copied()).unwrap();
    assert_eq!(counted().1 - live, 0, "boot keeps no steps");
    let first = bodies.get(41, &code[41]).unwrap();
    assert!(same(&first, &lower(&code[41]).unwrap()));
    // The table holds the one other reference.
    assert_eq!(Rc::strong_count(&first), 2);
    let live = counted().1;
    let again = bodies.get(41, &code[41]).unwrap();
    assert!(Rc::ptr_eq(&first, &again));
    assert_eq!(counted().1 - live, 0, "a second run lowers nothing");
}

#[test]
fn a_malformed_body_that_never_runs_is_still_refused_at_boot() {
    let mut code: Vec<_> = (0..100).map(|i| body(i, 1)).collect();
    code[99] = vec![0xff];
    let (plan, ranges) = pack(&code);
    assert!(Bodies::new(&plan, lower, ranges.iter().copied()).is_err());
    code[99] = vec![Opcode::Jump as u8, 0, 0, 0, 0];
    let (plan, ranges) = pack(&code);
    assert!(Bodies::new(&plan, lower, ranges.iter().copied()).is_err());
    assert!(Bodies::default().get(0, &code[0]).is_err());
}

#[test]
fn boot_of_fifty_thousand_arguments_and_a_thousand_actions_keeps_no_steps() {
    let args: Vec<_> = (0..50_000).map(|i| body(i, i % 5)).collect();
    let actions: Vec<_> = (0..1000).map(|i| body(i, 40)).collect();
    let (arg_plan, arg_ranges) = pack(&args);
    let (act_plan, act_ranges) = pack(&actions);
    let all = || args.iter().chain(&actions).map(Vec::as_slice);
    let ((calls, live), at) = (counted(), Instant::now());
    let eager = all().map(lower).collect::<Result<Vec<_>, _>>().unwrap();
    let eager_cost = (counted().0 - calls, counted().1 - live, at.elapsed());
    drop(eager);
    let ((calls, live), at) = (counted(), Instant::now());
    let lazy = (
        Bodies::new(&arg_plan, lower, arg_ranges.iter().copied()).unwrap(),
        Bodies::new(&act_plan, lower, act_ranges.iter().copied()).unwrap(),
    );
    let lazy_cost = (counted().0 - calls, counted().1 - live, at.elapsed());
    eprintln!("eager (allocations, retained bytes, time): {eager_cost:?}");
    eprintln!("lazy  (allocations, retained bytes, time): {lazy_cost:?}");
    assert_eq!(lazy_cost.1, 0, "boot keeps no steps");
    drop(lazy);
    assert!(eager_cost.1 > (51_000 * core::mem::size_of::<Step>()) as isize);
}

static LOWERED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn counting(bytes: &[u8]) -> Result<Vec<Step>, String> {
    LOWERED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    lower(bytes)
}

#[test]
fn rows_sharing_one_code_range_check_it_once_and_a_bad_one_is_still_refused() {
    let (plan, ranges) = pack(&[body(7, 3), body(8, 1), vec![0xff]]);
    let (shared, other, bad) = (ranges[0], ranges[1], ranges[2]);
    let rows = (0..1000).map(|_| shared).chain([other]);
    Bodies::new(&plan, counting, rows.clone()).unwrap();
    assert_eq!(LOWERED.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert!(Bodies::new(&plan, counting, rows.chain((0..1000).map(|_| bad))).is_err());
}
