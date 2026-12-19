//! Regression, parity, and counting-allocator checks for compact plan indexes.
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::code_pool::CodeInterner;
use exact_plan::input::PlanInput;
use exact_plan::table_id::ALL_MASK;
use exact_plan::{
    is_literal, ActionsRange, ArgsRange, BindingKind, BindingsRow, Code, ComponentSlotsRow,
    ComponentUsesRow, DerivesRange, EventKind, Opcode, Plan, RegionKind, SlotsRange, TypeKind,
    Value,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

struct CountingAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
    static PEAK_BYTES: Cell<isize> = const { Cell::new(0) };
    static TOTAL_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            LIVE_BYTES.with(|c| {
                let next = c.get() + layout.size() as isize;
                c.set(next);
                PEAK_BYTES.with(|p| {
                    if next > p.get() {
                        p.set(next);
                    }
                });
            });
            LIVE_ALLOCS.with(|c| c.set(c.get() + 1));
            TOTAL_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.with(|c| c.set(c.get() - layout.size() as isize));
        LIVE_ALLOCS.with(|c| c.set(c.get() - 1));
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = System.realloc(ptr, layout, new_size);
        if !next.is_null() {
            LIVE_BYTES.with(|c| {
                let cur = c.get() + new_size as isize - layout.size() as isize;
                c.set(cur);
                PEAK_BYTES.with(|p| {
                    if cur > p.get() {
                        p.set(cur);
                    }
                });
            });
            TOTAL_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy, Debug)]
struct Stats {
    retained_bytes: isize,
    retained_allocs: isize,
    peak_bytes: isize,
    total_allocs: usize,
    elapsed_ns: u128,
}

fn measure<T>(f: impl FnOnce() -> T) -> (T, Stats) {
    let b0 = LIVE_BYTES.with(Cell::get);
    let a0 = LIVE_ALLOCS.with(Cell::get);
    let t0 = TOTAL_ALLOCS.with(Cell::get);
    PEAK_BYTES.with(|p| p.set(b0));
    let start = Instant::now();
    let out = f();
    let elapsed_ns = start.elapsed().as_nanos();
    let b1 = LIVE_BYTES.with(Cell::get);
    let a1 = LIVE_ALLOCS.with(Cell::get);
    let p1 = PEAK_BYTES.with(Cell::get);
    let t1 = TOTAL_ALLOCS.with(Cell::get);
    (
        out,
        Stats {
            retained_bytes: b1 - b0,
            retained_allocs: a1 - a0,
            peak_bytes: p1 - b0,
            total_allocs: t1 - t0,
            elapsed_ns,
        },
    )
}

fn build_component_heavy_plan(defs: usize, uses_per_def: usize) -> Plan {
    let mut b = PlanBuilder::new(0x1234, 0x5678);
    let num = b.primitive(TypeKind::Number);
    let bool_ty = b.primitive(TypeKind::Bool);
    let c_true = b.constant(&Value::Bool(true));
    let c_zero = b.constant(&Value::Number(0.0));
    let c_unit = b.constant(&Value::Unit);
    let root = b.node(0, None, None, 0, &[], &[], None);

    let mut actions = Vec::with_capacity(defs.max(1));
    for i in 0..defs.max(1) {
        let mut a = Asm::new();
        a.load_param(0);
        a.number(i as f64);
        a.simple(Opcode::Add);
        let code = b.code(a);
        actions.push(b.action(&format!("act_{i}"), &[("x", num)], &[], code));
    }

    let mut def_ids = Vec::with_capacity(defs);
    for i in 0..defs {
        let (_, def_arms) = b.region(RegionKind::Each, None, None, 0, c_unit, c_unit, 1);
        let def_arm = def_arms[0];
        let local_slot = b.slot(&format!("ls_{i}"), bool_ty, c_true);
        b.set_slot_owner(local_slot, def_arm);
        let prop_derive = b.derive(&format!("pd_{i}"), num, c_zero);
        b.set_derive_unsettled(prop_derive, Some(def_arm));
        let def_id = b.component_def(
            &format!("Comp_{i}"),
            def_arm,
            DerivesRange {
                start: prop_derive.0,
                len: 1,
            },
        );
        let act_prop = b.action(&format!("on_{i}"), &[("p", num)], &[], c_unit);
        b.component_def_frame(
            def_id,
            SlotsRange {
                start: local_slot.0,
                len: 1,
            },
            ActionsRange {
                start: act_prop.0,
                len: 1,
            },
        );
        let inner = b.node(
            1,
            None,
            Some(def_arm),
            0,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: 1,
                expr: c_true,
                written: true,
            }],
            &[(EventKind::Press, act_prop, &[c_zero])],
            None,
        );
        b.component_slot(ComponentSlotsRow {
            def: def_id,
            parent: Some(inner),
            arm: None,
            order: 0,
        });
        def_ids.push((def_id, def_arm, inner));
    }

    // Build a shallow component DAG (each def i > 0 calls def i - 1 up to depth 4) plus root uses.
    for (i, &(def_id, _, _)) in def_ids.iter().enumerate() {
        for u in 0..uses_per_def {
            let parent = if u == 0 && i > 0 && i % 4 != 0 {
                def_ids[i - 1].2
            } else {
                root
            };
            let (_, fill_arms) = b.region(RegionKind::Each, None, None, 0, c_unit, c_unit, 1);
            let mut arg_asm = Asm::new();
            arg_asm.number((i * 100 + u) as f64);
            let arg_code = b.code(arg_asm);
            let use_id = b.component_use(
                ComponentUsesRow {
                    def: def_id,
                    parent: Some(parent),
                    arm: None,
                    order: (i * uses_per_def + u) as u32,
                    args: ArgsRange::default(),
                },
                &[arg_code],
            );
            b.component_use_frame(
                use_id,
                &[(actions[i % actions.len()], &[c_zero])],
                Some(fill_arms[0]),
            );
        }
    }

    // Add an unsettled literal alias chain for `is_literal`.
    let base = b.constant(&Value::Number(42.0));
    let mut prev = b.derive("lit_0", num, base);
    b.set_derive_unsettled(prev, None);
    for k in 1..=6 {
        let mut a = Asm::new();
        a.load_derive(prev);
        let c = b.code(a);
        prev = b.derive(&format!("lit_{k}"), num, c);
        b.set_derive_unsettled(prev, None);
    }

    b.finish().expect("valid component plan")
}

#[test]
fn component_validation_and_code_interner_parity() {
    let plan = build_component_heavy_plan(16, 4);
    let bytes: &'static [u8] = plan.encode().leak();
    let owned = PlanInput::decode::<ALL_MASK>(bytes).expect("owned decode");
    let mapped = PlanInput::decode_mapped::<ALL_MASK>(bytes).expect("mapped decode");
    assert_eq!(owned.plan(), mapped.plan());
    assert!(!mapped.plan().takes_event_record(EventKind::Press, 0));

    let mut interner = CodeInterner::new(mapped.plan());
    let mut unique = 0usize;
    for arg in &mapped.plan().args {
        let idx = interner
            .get_or_try_insert(arg.expr, |_| {
                unique += 1;
                Ok::<usize, ()>(unique)
            })
            .unwrap();
        let again = interner
            .get_or_try_insert(arg.expr, |_| Err::<usize, &str>("should hit"))
            .unwrap();
        assert_eq!(idx, again);
    }
    assert!(unique > 0);

    let last_derive = mapped.plan().derives.last().unwrap().body;
    assert!(is_literal(
        mapped.plan(),
        &mapped.plan().code_at(last_derive)
    ));
}

#[test]
fn bench_plan_indexes() {
    let bench = std::env::var_os("EXACT_HEAP_BENCH").is_some();
    let (defs, uses, bodies, reps) = if bench {
        (160, 12, 16_000, 11)
    } else {
        (12, 4, 256, 1)
    };

    let plan = build_component_heavy_plan(defs, uses);
    let bytes: &'static [u8] = plan.encode().leak();

    // 1. PlanInput::decode_mapped (exercises validate_components + validate_unsettled_in)
    let mut decode_samples = Vec::with_capacity(reps);
    let mut last_decode = None;
    for _ in 0..reps {
        let (decoded, st) = measure(|| PlanInput::decode_mapped::<ALL_MASK>(bytes).unwrap());
        decode_samples.push(st);
        last_decode = Some(decoded);
    }
    let decoded = last_decode.unwrap();

    // 2. CodeInterner over `bodies` expressions (25% unique, mirroring template body validation)
    let mut code_plan = Plan::default();
    let mut pool = Vec::new();
    let mut ranges = Vec::with_capacity(bodies);
    let unique_count = (bodies / 4).max(1);
    for i in 0..bodies {
        let k = i % unique_count;
        let offset = pool.len() as u32;
        pool.push(Opcode::Number as u8);
        pool.extend_from_slice(&(k as f64).to_le_bytes());
        pool.push(Opcode::Return as u8);
        ranges.push(Code {
            offset,
            len: (pool.len() as u32) - offset,
        });
    }
    code_plan.replace_code(pool);

    let mut intern_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (interner, st) = measure(|| {
            let mut interner = CodeInterner::new(&code_plan);
            for &c in &ranges {
                interner.get_or_try_insert(c, |_| Ok::<(), ()>(())).unwrap();
            }
            interner
        });
        intern_samples.push(st);
        drop(interner);
    }

    // 3. is_literal on unsettled derive chain
    let chain_code = decoded.plan().derives.last().unwrap().body;
    let chain_bytes = decoded.plan().code_at(chain_code);
    let mut lit_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (ok, st) = measure(|| {
            let mut count = 0usize;
            for _ in 0..(if bench { 2000 } else { 16 }) {
                count += usize::from(is_literal(decoded.plan(), &chain_bytes));
            }
            count
        });
        assert!(ok > 0);
        lit_samples.push(st);
    }

    // 4. takes_event_record on component-heavy plan and component-free plan
    let mut flat_b = PlanBuilder::new(0x1234, 0x5678);
    let num = flat_b.primitive(TypeKind::Number);
    let c_zero = flat_b.constant(&Value::Number(0.0));
    let c_unit = flat_b.constant(&Value::Unit);
    let flat_root = flat_b.node(0, None, None, 0, &[], &[], None);
    let act = flat_b.action("tap", &[("a", num)], &[], c_unit);
    for i in 0..(if bench { 1000 } else { 32 }) {
        flat_b.node(
            1,
            Some(flat_root),
            None,
            i,
            &[],
            &[(EventKind::Press, act, &[c_zero])],
            None,
        );
    }
    let flat_plan = flat_b.finish().unwrap();
    let mut evt_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (hit, st) = measure(|| flat_plan.takes_event_record(EventKind::Press, 0));
        assert!(!hit);
        evt_samples.push(st);
    }

    if bench {
        for (name, mut samples) in [
            ("plan_decode_mapped_components", decode_samples),
            ("plan_code_interner_16k", intern_samples),
            ("plan_is_literal_chain_2k", lit_samples),
            ("plan_takes_event_record_flat", evt_samples),
        ] {
            samples.sort_by_key(|s| s.elapsed_ns);
            let m = samples[samples.len() / 2];
            println!(
                "BENCH {name}: retained_bytes={} retained_allocs={} peak_bytes={} total_allocs={} median_us={:.2}",
                m.retained_bytes,
                m.retained_allocs,
                m.peak_bytes,
                m.total_allocs,
                m.elapsed_ns as f64 / 1000.0
            );
        }
    }
}
