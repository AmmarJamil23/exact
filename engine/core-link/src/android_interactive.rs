//! The shared linker selects conditional regions, press dispatch and evaluation.
//! Only scalar reads and local writes need no additional host services.
use exact_plan::{bytecode, Code, EventKind, Opcode::*, Plan, RegionKind, Stdlib};

#[derive(PartialEq)]
enum Body {
    Initializer,
    Read,
    Action,
}

fn supports(plan: &Plan, code: Code, body: Body) -> bool {
    let mut reads = false;
    for step in bytecode::instructions_of(plan.code_at(code)) {
        let Ok(step) = step else { return false };
        match step.op {
            Number | Bool | Str | Return => {}
            LoadSlot if body != Body::Initializer => reads = true,
            Add | Sub | Eq | Ne | Lt | Le | Gt | Ge | Not | Concat => {}
            Call if step.args[0] == Stdlib::ToString as u64 => {}
            StoreSlot if body == Body::Action => {}
            _ => return false,
        }
    }
    body != Body::Read || reads
}

pub(super) fn local_read(plan: &Plan, code: Code) -> bool {
    supports(plan, code, Body::Read)
}

pub(super) fn supported(plan: &Plan) -> bool {
    plan.slots.iter().all(|s| {
        !s.persist && !s.late && s.owner.is_none() && supports(plan, s.init, Body::Initializer)
    }) && plan.actions.iter().all(|a| {
        a.params.is_empty() && !a.writes.is_empty() && supports(plan, a.body, Body::Action)
    }) && plan
        .handlers
        .iter()
        .all(|h| h.event == EventKind::Press && h.args.is_empty())
        && plan
            .regions
            .iter()
            .all(|r| r.kind == RegionKind::When && local_read(plan, r.subject))
}
