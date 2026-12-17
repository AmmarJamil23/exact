//! Retained allocations belong to the forest, independently of its number of arms.
use exact_core::keyed::instances::{Instances, LocalWrites};
use exact_core_eval::{lower, Scope, Step, Trap};
use exact_core_plan::{
    vocab::{NodeType, PropId},
    TAB_REGIONS,
};
use exact_core_regions::template::{
    gated::{self, Gate, Stand},
    Forest,
};
use exact_plan::{
    asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow, Plan, RegionKind, SlotsId, TypeKind,
    Value,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    rc::Rc,
};

struct Counter;
thread_local! {
    static LIVE: Cell<(isize, isize)> = const {Cell::new((0, 0))};
}
fn count(blocks: isize, bytes: isize) {
    let _ = LIVE.try_with(|live| {
        let (n, size) = live.get();
        live.set((n + blocks, size + bytes));
    });
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            count(1, layout.size() as isize);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-1, -(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTER: Counter = Counter;

struct Toggle(bool);
impl Scope for Toggle {
    fn slot(&mut self, id: SlotsId, _: usize) -> Result<Value, Trap> {
        assert_eq!(id.0, 0);
        Ok(Value::Bool(self.0))
    }
    fn executable(&self, _: u32) -> Option<Rc<[Step]>> {
        None
    }
    fn cut(&self, _: Option<u32>) -> Option<u16> {
        None
    }
}
struct Open;
impl Gate for Open {
    fn holds(
        &mut self,
        _: u32,
        _: &str,
        _: &Instances<Value>,
        _: &LocalWrites<Value>,
        _: &mut Instances<Value>,
    ) -> Stand {
        Stand::Free
    }
}

fn load(b: &mut PlanBuilder, slot: SlotsId) -> exact_plan::Code {
    let mut asm = Asm::new();
    asm.load_slot(slot);
    b.code(asm)
}
fn plan() -> Plan {
    let mut b = PlanBuilder::new(1, 1);
    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let flag = b.primitive(TypeKind::Bool);
    let text = b.primitive(TypeKind::String);
    let off = b.constant(&Value::Bool(false));
    let toggle = b.slot("toggle", flag, off);
    let subject = load(&mut b, toggle);
    let mut sources = Vec::new();
    for i in 0..512 {
        let (_, arms) = b.region(RegionKind::When, Some(root), None, i, subject, off, 2);
        for arm in arms {
            let init = b.constant(&Value::str(&format!("label {}", arm.0)));
            let first = b.slot("first", text, init);
            b.set_slot_owner(first, arm);
            sources.push((arm, first));
        }
    }
    // A later slot can read an earlier one on the same arm even when other arms intervene.
    for (arm, first) in sources.into_iter().rev() {
        let init = load(&mut b, first);
        let second = b.slot("second", text, init);
        b.set_slot_owner(second, arm);
        let expr = load(&mut b, second);
        let label = BindingsRow {
            kind: BindingKind::Prop,
            id: PropId::Text as u16,
            expr,
            written: true,
        };
        let test_id = BindingsRow {
            id: PropId::TestId as u16,
            expr: b.constant(&Value::str(&format!("row-{}", arm.0))),
            ..label
        };
        b.node(
            NodeType::Text as u8,
            None,
            Some(arm),
            0,
            &[label, test_id],
            &[],
            None,
        );
    }
    b.finish().unwrap()
}
#[test]
fn arm_programs_share_storage_and_preserve_initializer_order() {
    let p = plan();
    let (n, size) = LIVE.get();
    let program = (TAB_REGIONS.lower)(&p, lower, None, None, None).unwrap();
    let (now, bytes) = LIVE.get();
    let forest = program.downcast_ref::<Forest>().unwrap();
    let mut live = Default::default();
    let writes = LocalWrites::default();
    for on in [false, true, false] {
        let (rows, next) = if on {
            gated::render(
                forest,
                &p,
                &mut Toggle(on),
                &live,
                &writes,
                &mut Open,
                &mut None,
            )
        } else {
            forest.render(&p, &mut Toggle(on), &live, &writes, &mut None)
        }
        .unwrap();
        assert_eq!(rows.len(), 512);
        for (i, row) in rows.iter().enumerate() {
            let arm = i * 2 + usize::from(!on);
            assert_eq!(
                row.row.text.as_ref().unwrap().text(),
                format!("label {arm}")
            );
            assert_eq!(
                row.row.test_id.as_ref().unwrap().text(),
                format!("row-{arm}")
            );
        }
        live = next;
    }
    let (blocks, held) = (now - n, bytes - size);
    println!("forest holds {blocks} blocks and {held} bytes");
    assert!(
        blocks < 24 && held < 320_000,
        "{blocks} blocks, {held} bytes"
    );
}

#[test]
fn invalid_initializer_on_a_closed_arm_is_refused_at_lowering() {
    let mut p = plan();
    let offset = p.slots[1].init.offset;
    p.code.to_mut()[offset as usize] = 0xff;
    let expected = lower(p.code(p.slots[1].init)).err().unwrap();
    assert_eq!(
        (TAB_REGIONS.lower)(&p, lower, None, None, None).err(),
        Some(expected)
    );
}
