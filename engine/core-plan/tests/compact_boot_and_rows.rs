//! Regression, parity, and counting-allocator checks for compact core-plan boot and keyed rows.
use exact_core::layout_seam::Constraints;
use exact_core_plan::{
    vocab::{NodeType, PropId, StyleId},
    Admitted, StyleColumn,
};
use exact_plan::{asm::Asm, builder::PlanBuilder, input::PlanInput, *};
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

fn build_cells_and_styles_plan(lists: usize, static_nodes: usize, derives: usize) -> Plan {
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let bool_ty = b.primitive(TypeKind::Bool);
    let str_ty = b.primitive(TypeKind::String);
    let list_num = b.list(num);

    let zero = b.constant(&Value::Number(0.0));
    let off = b.constant(&Value::Bool(false));
    let on = b.constant(&Value::Bool(true));
    let unit = b.constant(&Value::Unit);

    let flag = b.slot("flag", bool_ty, off);
    let init_items = b.constant(&Value::list(vec![Value::Number(1.0)]));
    let items_slot = b.slot("items", list_num, init_items);

    for i in 0..derives {
        let c = b.constant(&Value::Number(i as f64));
        let d = b.derive(&format!("d_{i}"), num, c);
        b.set_derive_unsettled(d, None);
    }

    // Closed display choice (`flex` / `none`) to trigger DisplayScope + style_selection.
    let s_flex = b.str("flex");
    let s_none = b.str("none");
    let mut disp_asm = Asm::new();
    disp_asm.load_slot(flag);
    let j_else = disp_asm.label();
    let j_end = disp_asm.label();
    disp_asm.jump_if_false(j_else);
    disp_asm.str(s_flex);
    disp_asm.jump(j_end);
    disp_asm.place(j_else);
    disp_asm.str(s_none);
    disp_asm.place(j_end);
    let disp_code = b.code(disp_asm);

    // Closed background color choice to trigger paint_choices::Keys::add.
    let s_bg1 = b.str("#112233");
    let s_bg2 = b.str("#445566");
    let mut bg_asm = Asm::new();
    bg_asm.load_slot(flag);
    let b_else = bg_asm.label();
    let b_end = bg_asm.label();
    bg_asm.jump_if_false(b_else);
    bg_asm.str(s_bg1);
    bg_asm.jump(b_end);
    bg_asm.place(b_else);
    bg_asm.str(s_bg2);
    bg_asm.place(b_end);
    let bg_code = b.code(bg_asm);

    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    // Many static text/view nodes (exercises sheet_headers + unsupported_blocks scans).
    let hello = b.constant(&Value::str("item"));
    for i in 0..static_nodes {
        let v = b.node(
            NodeType::View as u8,
            Some(root),
            None,
            i as u32,
            &[
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::BackgroundColor as u16,
                    expr: bg_code,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::Display as u16,
                    expr: disp_code,
                    written: true,
                },
            ],
            &[],
            None,
        );
        b.node(
            NodeType::Text as u8,
            Some(v),
            None,
            0,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::Text as u16,
                expr: hello,
                written: true,
            }],
            &[],
            None,
        );
    }

    // Padded lists with regional child rows (exercises lists::cells::select & Cells::apply).
    let mut subj_asm = Asm::new();
    subj_asm.load_slot(items_slot);
    let subj_code = b.code(subj_asm);
    let mut key_asm = Asm::new();
    key_asm.load_item(0);
    key_asm.call(Stdlib::ToString);
    let key_code = b.code(key_asm);
    let mut row_text_asm = Asm::new();
    row_text_asm.load_item(0);
    row_text_asm.call(Stdlib::ToString);
    let row_text = b.code(row_text_asm);

    for l in 0..lists {
        let list = b.node(
            NodeType::List as u8,
            Some(root),
            None,
            (static_nodes + l) as u32,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::ListRows as u16,
                expr: on,
                written: true,
            }],
            &[],
            None,
        );
        let (_, arms) = b.region(
            RegionKind::Each,
            Some(list),
            None,
            0,
            subj_code,
            key_code,
            1,
        );
        for c in 0..4u32 {
            let row = b.node(NodeType::View as u8, None, Some(arms[0]), c, &[], &[], None);
            b.node(
                NodeType::Text as u8,
                Some(row),
                Some(arms[0]),
                0,
                &[BindingsRow {
                    kind: BindingKind::Prop,
                    id: PropId::Text as u16,
                    expr: row_text,
                    written: true,
                }],
                &[],
                None,
            );
        }
    }

    let _ = (str_ty, zero, unit);
    b.finish().expect("valid cells/styles plan")
}

fn build_keyed_list_plan() -> Plan {
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let list_num = b.list(num);
    let initial = b.constant(&Value::list(Vec::new()));
    let items = b.slot("items", list_num, initial);
    let zero_tag = b.constant(&Value::Number(0.0));
    let tag = b.slot("tag", num, zero_tag);

    let mut set_items = Asm::new();
    set_items.load_param(0);
    set_items.store_slot(items);
    let set_items_code = b.code(set_items);
    b.action("set_items", &[("next", list_num)], &[items], set_items_code);

    let mut bump = Asm::new();
    bump.load_slot(tag);
    bump.number(1.0);
    bump.simple(Opcode::Add);
    bump.store_slot(tag);
    let bump_code = b.code(bump);
    b.action("bump", &[], &[tag], bump_code);

    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut subj = Asm::new();
    subj.load_slot(items);
    let subj_code = b.code(subj);
    let mut key = Asm::new();
    key.load_item(0);
    key.call(Stdlib::ToString);
    let key_code = b.code(key);
    let (_, arms) = b.region(
        RegionKind::Each,
        Some(root),
        None,
        0,
        subj_code,
        key_code,
        1,
    );

    let mut label = Asm::new();
    label.load_item(0);
    label.load_slot(tag);
    label.simple(Opcode::Add);
    label.call(Stdlib::ToString);
    let label_code = b.code(label);
    b.node(
        NodeType::Text as u8,
        None,
        Some(arms[0]),
        0,
        &[BindingsRow {
            kind: BindingKind::Prop,
            id: PropId::Text as u16,
            expr: label_code,
            written: true,
        }],
        &[],
        None,
    );
    b.finish().expect("valid keyed list plan")
}

#[test]
fn cells_and_keyed_row_growth_parity() {
    let plan = build_cells_and_styles_plan(4, 16, 16);
    let bytes: &'static [u8] = plan.encode().leak();
    let input = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(bytes).unwrap();
    let links = exact_core_link::dynamic(StyleColumn::Ios);
    let admitted = Admitted::<true, { u32::MAX }>::new(input, links).unwrap();
    let session = admitted
        .boot(1u64, Constraints::new(400 * 64, 800 * 64), "/", 0.0)
        .unwrap();
    assert!(session.reader().len() > 16);

    // Keyed list append across capacity growth + reorder + trim.
    let list_plan = build_keyed_list_plan();
    let lbytes: &'static [u8] = list_plan.encode().leak();
    let linput = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(lbytes).unwrap();
    let llinks = exact_core_link::dynamic(StyleColumn::Web);
    let ladmitted = Admitted::<true, { u32::MAX }>::new(linput, llinks).unwrap();
    let mut lsession = ladmitted
        .boot(2u64, Constraints::new(400 * 64, 800 * 64), "/", 0.0)
        .unwrap();

    let v1: Vec<Value> = (0..64).map(|i| Value::Number(i as f64)).collect();
    lsession.action(ActionsId(0), &[Value::list(v1)]).unwrap();
    assert_eq!(lsession.reader().len(), 65);

    // Append 1 row past exact capacity (64 -> 65) to exercise GrowAppend.
    let v2: Vec<Value> = (0..65).map(|i| Value::Number(i as f64)).collect();
    lsession.action(ActionsId(0), &[Value::list(v2)]).unwrap();
    assert_eq!(lsession.reader().len(), 66);

    // Reorder (reverse first 10) and trim.
    let mut v3: Vec<Value> = (0..10).rev().map(|i| Value::Number(i as f64)).collect();
    v3.extend((10..40).map(|i| Value::Number(i as f64)));
    lsession.action(ActionsId(0), &[Value::list(v3)]).unwrap();
    assert_eq!(lsession.reader().len(), 41);

    // Truncate down to 12.
    let v4: Vec<Value> = (0..12).map(|i| Value::Number(i as f64)).collect();
    lsession.action(ActionsId(0), &[Value::list(v4)]).unwrap();
    assert_eq!(lsession.reader().len(), 13);
}

#[test]
fn bench_core_plan_boot_and_rows() {
    let bench = std::env::var_os("EXACT_HEAP_BENCH").is_some();
    let (lists, static_nodes, derives, row_n, reps) = if bench {
        (80, 1_500, 600, 1_024, 9)
    } else {
        (4, 32, 16, 64, 1)
    };

    let plan = build_cells_and_styles_plan(lists, static_nodes, derives);
    let bytes: &'static [u8] = plan.encode().leak();
    let links = exact_core_link::dynamic(StyleColumn::Ios);

    let mut admit_samples = Vec::with_capacity(reps);
    let mut boot_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let input = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(bytes).unwrap();
        let (admitted, st_admit) =
            measure(|| Admitted::<true, { u32::MAX }>::new(input, links).unwrap());
        admit_samples.push(st_admit);
        let (session, st_boot) = measure(|| {
            admitted
                .boot(1u64, Constraints::new(800 * 64, 600 * 64), "/", 0.0)
                .unwrap()
        });
        assert!(session.reader().len() as usize > static_nodes);
        boot_samples.push(st_boot);
        drop(session);
    }

    // Keyed list grow-append benchmark (row_n -> row_n + 1 -> row_n + 16)
    let list_plan = build_keyed_list_plan();
    let lbytes: &'static [u8] = list_plan.encode().leak();
    let llinks = exact_core_link::dynamic(StyleColumn::Web);
    let base_vals: Vec<Value> = (0..row_n).map(|i| Value::Number(i as f64)).collect();
    let grow_vals: Vec<Value> = (0..=row_n).map(|i| Value::Number(i as f64)).collect();
    let mut append_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let linput = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(lbytes).unwrap();
        let ladmitted = Admitted::<true, { u32::MAX }>::new(linput, llinks).unwrap();
        let mut s = ladmitted
            .boot(2u64, Constraints::new(800 * 64, 600 * 64), "/", 0.0)
            .unwrap();
        s.action(ActionsId(0), &[Value::list(base_vals.clone())])
            .unwrap();
        let (_, st) = measure(|| {
            s.action(ActionsId(0), &[Value::list(grow_vals.clone())])
                .unwrap();
        });
        assert_eq!(s.reader().len() as usize, row_n + 2);
        append_samples.push(st);
    }

    if bench {
        for (name, mut samples) in [
            ("core_plan_admit_ios_lists_styles", admit_samples),
            ("core_plan_boot_ios_lists_styles", boot_samples),
            ("core_plan_keyed_rows_grow_append", append_samples),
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
