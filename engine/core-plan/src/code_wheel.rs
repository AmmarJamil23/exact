use super::Scan;
use exact_plan::Opcode;

/// A wheel veto must be known before AppKit starts native scrolling. A branch
/// before the command requires a decision the host cannot make locally.
pub fn wheel_consumption(plan: &exact_plan::Plan, id: exact_plan::ActionsId) -> Option<bool> {
    let (bytes, _) = plan.read_code(plan.code(plan.action(id).body));
    let mut straight = true;
    let mut policy = Some(false);
    Scan::default().walk(bytes, |ins| match ins.op {
        Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone | Opcode::Return => {
            straight = false
        }
        Opcode::Command
            if plan.str(ins.string.unwrap()) == "preventDefault" && policy != Some(true) =>
        {
            policy = straight.then_some(true);
        }
        _ => {}
    });
    policy
}

pub(crate) fn optional_record(kind: exact_plan::EventKind) -> bool {
    use exact_plan::EventKind::*;
    matches!(
        kind,
        Pointerdown | Pointermove | Pointerup | Wheel | Historyswipe
    )
}

pub(crate) fn conditional_wheel_veto(plan: &exact_plan::Plan) -> bool {
    plan.handlers.iter().any(|h| {
        h.event == exact_plan::EventKind::Wheel && wheel_consumption(plan, h.action).is_none()
    })
}
