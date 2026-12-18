use exact_core::layout_seam::Constraints;
use exact_core_plan::{
    vocab::{NodeType, PropId, StyleId},
    Admitted, StyleColumn,
};
use exact_plan::{asm::Asm, builder::PlanBuilder, input::PlanInput, *};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct CountingAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            LIVE_BYTES.with(|c| c.set(c.get() + layout.size() as isize));
            LIVE_ALLOCS.with(|c| c.set(c.get() + 1));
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
            LIVE_BYTES.with(|c| c.set(c.get() + new_size as isize - layout.size() as isize));
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn live() -> (isize, isize) {
    (LIVE_ALLOCS.with(Cell::get), LIVE_BYTES.with(Cell::get))
}

fn build_multi_tab_plan(tabs: usize, sections_per_tab: usize) -> Plan {
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let num_ty = b.primitive(TypeKind::Number);
    let zero = b.constant(&Value::Number(0.0));
    let off = b.constant(&Value::Bool(false));

    let active = b.slot("active_tab", num_ty, zero);
    let counter = b.slot("counter", num_ty, zero);

    let mut switch_asm = Asm::new();
    switch_asm.load_param(0);
    switch_asm.store_slot(active);
    let switch_code = b.code(switch_asm);
    let _switch = b.action("switch", &[("tab", num_ty)], &[active], switch_code);

    let mut inc_asm = Asm::new();
    inc_asm.load_slot(counter);
    inc_asm.number(1.0);
    inc_asm.simple(Opcode::Add);
    inc_asm.store_slot(counter);
    let inc_code = b.code(inc_asm);
    let _inc = b.action("inc", &[], &[counter], inc_code);

    let s_flex = b.constant(&Value::str("flex"));
    let s_col = b.constant(&Value::str("column"));
    let n_8 = b.constant(&Value::Number(8.0));
    let n_12 = b.constant(&Value::Number(12.0));
    let n_16 = b.constant(&Value::Number(16.0));
    let n_24 = b.constant(&Value::Number(24.0));
    let n_100 = b.constant(&Value::Number(100.0));

    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    for tab in 0..tabs {
        let mut cond_asm = Asm::new();
        cond_asm.load_slot(active);
        cond_asm.number(tab as f64);
        cond_asm.simple(Opcode::Eq);
        let tab_cond = b.code(cond_asm);

        let (_, tab_arms) = b.region(
            RegionKind::When,
            Some(root),
            None,
            tab as u32,
            tab_cond,
            off,
            2,
        );
        let tab_arm = tab_arms[0];

        // Arm-owned slot inside each tab arm to exercise sparse lazy initializers.
        let init_code = b.constant(&Value::Number((tab * 10 + 5) as f64));
        let local_slot = b.slot(&format!("tab_{tab}_local"), num_ty, init_code);
        b.set_slot_owner(local_slot, tab_arm);

        let container = b.node(
            NodeType::View as u8,
            None,
            Some(tab_arm),
            0,
            &[
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::Display as u16,
                    expr: s_flex,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::FlexDirection as u16,
                    expr: s_col,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::PaddingTop as u16,
                    expr: n_8,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::PaddingBottom as u16,
                    expr: n_8,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::PaddingLeft as u16,
                    expr: n_12,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::PaddingRight as u16,
                    expr: n_12,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::Width as u16,
                    expr: n_100,
                    written: true,
                },
            ],
            &[],
            None,
        );

        let mut summary_asm = Asm::new();
        summary_asm.load_slot(counter);
        summary_asm.load_slot(local_slot);
        summary_asm.simple(Opcode::Add);
        summary_asm.call(Stdlib::ToString);
        let summary_code = b.code(summary_asm);
        let tid = b.constant(&Value::str(&format!("tab-{tab}-val")));

        b.node(
            NodeType::Text as u8,
            Some(container),
            Some(tab_arm),
            0,
            &[
                BindingsRow {
                    kind: BindingKind::Prop,
                    id: PropId::TestId as u16,
                    expr: tid,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Prop,
                    id: PropId::Text as u16,
                    expr: summary_code,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::FontSize as u16,
                    expr: n_16,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::MinHeight as u16,
                    expr: n_24,
                    written: true,
                },
            ],
            &[],
            None,
        );

        for sec in 0..sections_per_tab {
            let (_, sec_arms) = b.region(
                RegionKind::When,
                Some(container),
                Some(tab_arm),
                (sec + 1) as u32,
                tab_cond,
                off,
                2,
            );
            let sec_arm = sec_arms[0];
            let label = b.constant(&Value::str(&format!("tab-{tab}-sec-{sec}")));
            let sec_box = b.node(
                NodeType::View as u8,
                None,
                Some(sec_arm),
                0,
                &[
                    BindingsRow {
                        kind: BindingKind::Style,
                        id: StyleId::Display as u16,
                        expr: s_flex,
                        written: true,
                    },
                    BindingsRow {
                        kind: BindingKind::Style,
                        id: StyleId::PaddingTop as u16,
                        expr: n_8,
                        written: true,
                    },
                    BindingsRow {
                        kind: BindingKind::Style,
                        id: StyleId::PaddingBottom as u16,
                        expr: n_8,
                        written: true,
                    },
                    BindingsRow {
                        kind: BindingKind::Style,
                        id: StyleId::PaddingLeft as u16,
                        expr: n_12,
                        written: true,
                    },
                    BindingsRow {
                        kind: BindingKind::Style,
                        id: StyleId::PaddingRight as u16,
                        expr: n_12,
                        written: true,
                    },
                ],
                &[],
                None,
            );
            b.node(
                NodeType::Text as u8,
                Some(sec_box),
                Some(sec_arm),
                0,
                &[
                    BindingsRow {
                        kind: BindingKind::Prop,
                        id: PropId::Text as u16,
                        expr: label,
                        written: true,
                    },
                    BindingsRow {
                        kind: BindingKind::Style,
                        id: StyleId::FontSize as u16,
                        expr: n_16,
                        written: true,
                    },
                ],
                &[],
                None,
            );
        }
    }

    b.finish().expect("valid multi-tab plan")
}

#[test]
fn cold_region_arms_defer_template_lowering_until_first_mount_and_switch_identically() {
    let plan = build_multi_tab_plan(12, 160);
    let bytes = plan.encode();
    let input = PlanInput::decode::<{ table_id::ALL_MASK }>(&bytes).expect("decode");
    let links = exact_core_link::dynamic(StyleColumn::Web);
    let admitted = Admitted::<true, { u32::MAX }>::new(input, links).expect("admit");

    // Eagerly lowering 12 tabs * 160 sections (~3,865 nodes, ~1,932 regions, ~15,500 bindings)
    // previously allocated >2.5 MiB and >15,000 blocks inside `regions::lower`.
    let rlink = links.regions.expect("regions link");
    let (a0, b0) = live();
    let lowered = (rlink.lower)(
        admitted.plan(),
        links.body.lower,
        links.styles,
        links.columns,
        None,
    )
    .expect("lower");
    let (a1, b1) = live();
    let lower_bytes = b1 - b0;
    let lower_allocs = a1 - a0;
    drop(lowered);

    assert!(
        lower_bytes < 120_000 && lower_allocs < 20,
        "expected compact lazy forest at lower time, retained {lower_bytes} B ({lower_allocs} allocs)"
    );

    let mut session = admitted
        .boot(1u64, Constraints::new(800 * 64, 600 * 64), "/", 0.0)
        .expect("boot");

    let tab0 = session.target("tab-0-val").expect("tab 0 mounted at boot");
    assert_eq!(session.reader().get(tab0).unwrap().text, "5");
    assert!(session.target("tab-7-val").is_none());

    // Update active tab before switching.
    session.action(ActionsId(1), &[]).expect("inc counter");
    let tab0 = session.target("tab-0-val").expect("tab 0 updated");
    assert_eq!(session.reader().get(tab0).unwrap().text, "6");

    // Switch to cold tab 7: resolves its arm, owned slot initializer (75), and bindings on demand.
    session
        .action(ActionsId(0), &[Value::Number(7.0)])
        .expect("switch to cold tab 7");
    assert!(session.target("tab-0-val").is_none());
    let tab7 = session
        .target("tab-7-val")
        .expect("tab 7 mounted on demand");
    assert_eq!(session.reader().get(tab7).unwrap().text, "76");

    // Hot rerender on the newly mounted tab.
    session
        .action(ActionsId(1), &[])
        .expect("inc counter on tab 7");
    let tab7 = session.target("tab-7-val").expect("tab 7 rerendered");
    assert_eq!(session.reader().get(tab7).unwrap().text, "77");

    // Switch back to tab 0 and confirm clean re-initialization.
    session
        .action(ActionsId(0), &[Value::Number(0.0)])
        .expect("switch back to tab 0");
    let tab0 = session.target("tab-0-val").expect("tab 0 remounted");
    assert_eq!(session.reader().get(tab0).unwrap().text, "7");
}
