//! Register allocation for long arithmetic bindings on a projected row (LLP 1190 C9.2).
//! The first step reads a slot. The rest can only observe that value and the row item.
use super::{execute, lower, Frame, Fuel, Opcode, Plan, Scope, Step, Trap, Value};
#[cfg(exact_core_no_std)]
use crate::no_std_prelude::*;
use exact_plan::Stdlib;

pub type RowNumber = Box<dyn Fn(&Plan, &mut dyn Scope, &Value) -> Result<Value, Trap>>;

/// Select only the original handlers. A linked body can replace a step.
pub fn row_number(wire: &[u8], steps: &[Step]) -> Option<RowNumber> {
    if !(16..=512).contains(&steps.len()) || wire.len() > 8192 {
        return None;
    }
    let body = lower(wire).ok()?;
    if body.len() != steps.len()
        || body.iter().zip(steps).any(|(a, b)| {
            a.pc != b.pc || a.operand != b.operand || !core::ptr::fn_addr_eq(a.run, b.run)
        })
    {
        return None;
    }
    let code = prepare(wire, &body)?;
    Some(Box::new(move |plan, scope, item| {
        let first = &body[0];
        let id = u32::try_from(first.operand)
            .ok()
            .filter(|&i| (i as usize) < plan.slots.len())
            .ok_or(Trap::Malformed { pc: first.pc })?;
        let value = scope.slot(exact_plan::SlotsId(id), first.pc)?;
        if let Some(n) = value.as_number().and_then(|x| evaluate(&code, x, item)) {
            return Ok(Value::Number(n));
        }
        // A nonnumeric field may be valid on another branch. Resume with the
        // original slot value so the scope observes exactly one read.
        let mut fuel = Fuel::default();
        let mut frame = Frame::new(&body, plan, scope, &mut fuel);
        frame.stack.push(value);
        frame.next = 1;
        execute(&mut frame)
    }))
}

#[derive(Copy, Clone)]
enum Action {
    Field(u16),
    Constant(f64),
    Copy(u8),
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    Max,
    Min,
    Floor,
    Ceil,
    Lt,
    Gt,
    Eq,
    Jump(u16),
    Branch(u16),
    Skip,
    Return,
}

// Locals occupy the bottom registers. At each forward join the two paths
// must agree on the full stack, including which registers hold booleans.
#[derive(Clone, Copy, Default, PartialEq)]
struct Shape {
    depth: u8,
    locals: u8,
    flags: u32,
}
impl Shape {
    fn push(&mut self, boolean: bool) -> Option<()> {
        if self.depth >= 32 {
            return None;
        }
        self.flags |= (boolean as u32) << self.depth;
        self.depth += 1;
        Some(())
    }
    fn pop(&mut self) -> Option<bool> {
        if self.depth <= self.locals {
            return None;
        }
        self.depth -= 1;
        let bit = 1u32 << self.depth;
        let boolean = self.flags & bit != 0;
        self.flags &= !bit;
        Some(boolean)
    }
}

#[derive(Copy, Clone)]
struct Instruction {
    action: Action,
    dst: u8,
    left: u8,
    right: u8,
}

// Only a move immediately before its consumer can disappear. Never
// reach behind a jump target, even when the target emits no instruction.
fn emit(code: &mut Vec<Instruction>, start: usize, dst: u8, action: Action) {
    use Action::*;
    match action {
        Skip => return,
        Copy(from) if from == dst + 1 && code.len() > start => {
            // Dropping a local moves the result into its slot. Let the
            // producer write there after reading its original operands.
            let prev = code.last_mut().unwrap();
            if prev.dst == from && !matches!(prev.action, Jump(_) | Branch(_)) {
                prev.dst = dst;
                return;
            }
        }
        _ => (),
    }
    let mut source = |slot| {
        if code.len() > start {
            let prev = *code.last().unwrap();
            if let Copy(from) = prev.action {
                if prev.dst == slot {
                    code.pop();
                    return from;
                }
            }
        }
        slot
    };
    let (left, right) = match action {
        Field(_) | Constant(_) | Copy(_) | Jump(_) | Skip => (0, 0),
        Neg | Floor | Ceil | Branch(_) | Return => (source(dst), 0),
        _ => {
            let right = source(dst + 1);
            let left = if right == dst { dst } else { source(dst) };
            (left, right)
        }
    };
    code.push(Instruction {
        action,
        dst,
        left,
        right,
    });
}

fn prepare(wire: &[u8], body: &[Step]) -> Option<Vec<Instruction>> {
    use Action::*;
    let instruction = |i: usize| {
        let bytes = wire.get(body.get(i)?.pc..)?;
        super::instruction(&mut exact_plan::bytes::Reader::new(bytes)).ok()
    };
    if instruction(0)?.0 != Opcode::LoadSlot {
        return None;
    }
    let mut shape = Shape::default();
    shape.push(false)?;
    let mut labels = vec![None; body.len()];
    let mut code = Vec::with_capacity(body.len());
    let mut positions = vec![0u16; body.len()];
    let mut start = 0;
    let mut next = Some(shape);
    let mut i = 1;
    while i < body.len() {
        positions[i] = code.len() as u16;
        let mut stack = next.or(labels[i])?;
        if labels[i].is_some_and(|k| k != stack) {
            return None;
        }
        if labels[i].is_some() {
            start = code.len();
        }
        let (op, args) = instruction(i)?;
        let operand = body[i].operand;
        let mut dest = stack.depth;
        let action = match op {
            Opcode::Number => {
                stack.push(false)?;
                Constant(f64::from_bits(operand))
            }
            Opcode::LoadItem if operand == 0 && instruction(i + 1)?.0 == Opcode::Field => {
                i += 1;
                if labels[i].is_some() {
                    return None;
                }
                stack.push(false)?;
                Field(body[i].operand as u16)
            }
            Opcode::LoadLocal if operand < u64::from(stack.locals) => {
                stack.push(stack.flags & (1u32 << operand) != 0)?;
                Copy(operand as u8)
            }
            Opcode::BindLocal if stack.depth == stack.locals + 1 => {
                stack.locals += 1;
                Skip
            }
            Opcode::DropLocal if stack.locals > 0 && stack.depth == stack.locals + 1 => {
                stack.locals -= 1;
                let ty = stack.pop()?;
                stack.pop()?;
                dest = stack.depth;
                stack.push(ty)?;
                Copy(dest + 1)
            }
            Opcode::Jump | Opcode::JumpIfFalse => {
                // Lowering resolved and checked the forward target.
                let target = operand as usize;
                if op == Opcode::JumpIfFalse {
                    if !stack.pop()? {
                        return None;
                    }
                    dest = stack.depth;
                }
                if labels
                    .get_mut(target)?
                    .replace(stack)
                    .is_some_and(|v| v != stack)
                {
                    return None;
                }
                if op == Opcode::Jump {
                    Jump(target as u16)
                } else {
                    Branch(target as u16)
                }
            }
            Opcode::Return if i + 1 == body.len() && !stack.pop()? => {
                dest = stack.depth;
                Return
            }
            _ => {
                let math = match op {
                    Opcode::Neg => Neg,
                    Opcode::Add => Add,
                    Opcode::Sub => Sub,
                    Opcode::Mul => Mul,
                    Opcode::Div => Div,
                    Opcode::Rem => Rem,
                    Opcode::Lt => Lt,
                    Opcode::Gt => Gt,
                    Opcode::Eq => Eq,
                    Opcode::Call => match Stdlib::from_wire(args[0] as u8)? {
                        Stdlib::Floor => Floor,
                        Stdlib::Ceil => Ceil,
                        Stdlib::Max => Max,
                        Stdlib::Min => Min,
                        _ => return None,
                    },
                    _ => return None,
                };
                let boolean = stack.pop()?;
                if boolean && !matches!(math, Eq) {
                    return None;
                }
                if !matches!(math, Neg | Floor | Ceil) && stack.pop()? != boolean {
                    return None;
                }
                dest = stack.depth;
                stack.push(matches!(math, Eq | Lt | Gt))?;
                math
            }
        };
        emit(&mut code, start, dest, action);
        i += 1;
        next = (op != Opcode::Jump).then_some(stack);
    }
    for op in &mut code {
        if let Jump(i) | Branch(i) = &mut op.action {
            *i = positions[*i as usize];
        }
    }
    matches!(code.last()?.action, Return).then_some(code)
}

fn evaluate(code: &[Instruction], input: f64, item: &Value) -> Option<f64> {
    use Action::*;
    let mut r = [0.0; 32];
    r[0] = input;
    let mut pc = 0;
    loop {
        let op = *code.get(pc)?;
        pc += 1;
        let (j, k) = (op.left as usize, op.right as usize);
        let value = match op.action {
            Field(index) => {
                let Value::Record(fields) = item else {
                    return None;
                };
                fields.get(index as usize)?.as_number()?
            }
            Constant(c) => c,
            Copy(i) => r[i as usize],
            Add => r[j] + r[k],
            Sub => r[j] - r[k],
            Mul => r[j] * r[k],
            Div => r[j] / r[k],
            Rem => super::expressions::rem_f64(r[j], r[k]),
            Neg => -r[j],
            Max => exact_stdlib::number::js_max(r[j], r[k]),
            Min => exact_stdlib::number::js_min(r[j], r[k]),
            #[cfg(not(exact_core_no_std))]
            Floor => r[j].floor(),
            #[cfg(exact_core_no_std)]
            Floor => libm::floor(r[j]),
            #[cfg(not(exact_core_no_std))]
            Ceil => r[j].ceil(),
            #[cfg(exact_core_no_std)]
            Ceil => libm::ceil(r[j]),
            Eq => f64::from(r[j] == r[k]),
            Gt => f64::from(r[j] > r[k]),
            Lt => f64::from(r[j] < r[k]),
            Jump(next) => {
                pc = next as usize;
                continue;
            }
            Branch(next) => {
                if r[j] == 0. {
                    pc = next as usize;
                }
                continue;
            }
            Skip => continue,
            Return => return Some(r[j]),
        };
        r[op.dst as usize] = value;
    }
}
