//! Bounded analysis of authored line-height values, including template operands.
use super::*;
use alloc::rc::Rc;
use exact_plan::{Code, SlotsId, Stdlib, TypeKind};

// A local and both arms of a choice can share the same results. The flag
// records whether a value can reach the first mount without an action.
type Candidates = Rc<Vec<(Value, bool)>>;

// Cache complete reads. An active slot or derive records its stack depth.
#[derive(Default)]
pub(super) struct HeightReads {
    writers: Option<BTreeMap<u32, Rc<Vec<Code>>>>,
    values: BTreeMap<(bool, u32), Result<Candidates, usize>>,
    earliest: usize,
    depth: usize,
    remaining: usize,
}

// Guards, unused locals and unrelated stores can discard a load without
// visiting any of its writers. Resolve it only when a value is needed.
#[derive(Clone, Default)]
enum Operand {
    #[default]
    Unknown,
    Ready(Candidates),
    Load(bool, u32),
}

#[derive(Default)]
struct Template {
    locals: Rc<Vec<Operand>>,
    stack: Vec<Operand>,
    joined: bool,
}

impl HeightReads {
    fn charge(&mut self, cost: usize) -> Option<()> {
        let Some(left) = self.remaining.checked_sub(cost) else {
            self.earliest = 0;
            return None;
        };
        self.remaining = left;
        Some(())
    }

    // Interned actions share bodies. Visit each write range once per expression,
    // charging even overlapping ranges in plans not produced by the builder.
    fn writers(&mut self, p: &Plan, id: u32) -> Option<Rc<Vec<Code>>> {
        if self.writers.is_none() {
            let mut seen = alloc::collections::BTreeSet::new();
            let mut index = BTreeMap::<_, Rc<Vec<Code>>>::new();
            for action in p.actions.iter() {
                self.charge(1 + action.writes.len as usize)?;
                let body = action.body;
                for w in action.writes.iter() {
                    let slot = p.write(w).slot.0;
                    if seen.insert((slot, body.offset, body.len)) {
                        Rc::make_mut(index.entry(slot).or_default()).push(body);
                    }
                }
            }
            self.writers = Some(index);
        }
        let bodies = self.writers.as_ref()?.get(&id)?.clone();
        // Pay for every dispatch, including an empty or unaffordable body.
        self.charge(bodies.len())?;
        Some(bodies)
    }

    fn pop(&mut self, p: &Plan, t: &mut Template) -> Candidates {
        let key @ (slot, id) = match t.stack.pop().unwrap_or_default() {
            Operand::Ready(values) => return values,
            Operand::Load(slot, id) => (slot, id),
            Operand::Unknown => return Candidates::default(),
        };
        if let Some(v) = self.values.get(&key) {
            return v.clone().unwrap_or_else(|active| {
                self.earliest = self.earliest.min(active);
                Candidates::default()
            });
        }
        let ty = if slot {
            p.slots.get(id as usize).map(|r| r.ty)
        } else {
            p.derives.get(id as usize).map(|r| r.ty)
        };
        let kind = ty.map(|ty| p.type_(ty)).and_then(|row| match row.kind {
            TypeKind::Option => Some(p.type_(row.elem?).kind),
            kind => Some(kind),
        });
        if !matches!(kind, Some(TypeKind::Number | TypeKind::String))
            || (slot && Some(SlotsId(id)) == p.router)
        {
            return Candidates::default();
        }
        if self.depth == crate::code::MAX_CHOICE_DEPTH {
            self.earliest = 0;
            return Candidates::default();
        }
        // Zero invalidates the whole read if its work or depth limit is hit.
        self.depth += 1;
        let previous = core::mem::replace(&mut self.earliest, self.depth);
        self.values.insert(key, Err(self.depth));
        let mut values = Vec::new();
        if slot {
            self.heights::<false>(p, p.slot(SlotsId(id)).init, None, &mut values);
            if let Some(bodies) = self.writers(p, id) {
                for &body in bodies.iter() {
                    self.heights::<false>(p, body, Some(id), &mut values);
                }
            }
        } else if let Some(body) = crate::code::alternative_body(p, id) {
            self.heights::<false>(p, body, None, &mut values);
        }
        let result = Rc::new(values);
        // A dependency that read an unfinished ancestor must be revisited.
        if self.earliest < self.depth {
            self.values.remove(&key);
        } else {
            self.values.insert(key, Ok(result.clone()));
        }
        self.depth -= 1;
        self.earliest = self.earliest.min(previous);
        result
    }

    pub(super) fn heights<const FIXED: bool>(
        &mut self,
        p: &Plan,
        body: Code,
        writer: Option<u32>,
        output: &mut Vec<(Value, bool)>,
    ) -> Option<()> {
        use core::option::Option::{None, Some};
        use exact_plan::Opcode::*;
        if self.depth == 0 {
            let wire = p.code_len() + p.actions.len() + p.writes.len();
            self.remaining = wire.saturating_mul(8);
        }
        self.charge(body.len as usize)?;
        let code = p.code_at(body);
        let mut reader = exact_plan::bytes::Reader::new(&code);
        let mut joins = BTreeMap::<usize, Candidates>::new();
        let mut scopes = BTreeMap::<_, (_, usize)>::new();
        let mut t = Template::default();
        let mut fixed = true;
        while !reader.is_empty() {
            if let Some((locals, depth)) = scopes.remove(&reader.position()) {
                t.locals = locals;
                self.charge(depth.saturating_sub(t.stack.len()))?;
                t.stack.resize_with(depth, Operand::default);
            }
            if let Some(mut choices) = joins.remove(&reader.position()) {
                let other = self.pop(p, &mut t);
                self.merge(&mut choices, other)?;
                t.stack.push(Operand::Ready(choices));
            }
            let (op, [arg, ..]) = exact_core_eval::instruction(&mut reader).ok()?;
            if matches!(op, BindLocal | DropLocal) && Rc::strong_count(&t.locals) > 1 {
                self.charge(t.locals.len())?;
            }
            let depth = t.stack.len();
            if self.step(&mut t, p, op, arg).is_some() {
                continue;
            }
            if FIXED && op != Return {
                return None;
            }
            let operand = arg as usize;
            match op {
                JumpIfFalse | JumpIfNone => {
                    if op == JumpIfFalse {
                        t.stack.pop();
                    }
                    scopes.insert(operand, (t.locals.clone(), t.stack.len()));
                }
                Jump => {
                    let top = self.pop(p, &mut t);
                    self.merge(joins.entry(operand).or_default(), top)?;
                }
                LoadSlot | LoadDerive => t.stack.push(Operand::Load(op == LoadSlot, arg as u32)),
                // Keep the scalar payload. A match pops it on the absent arm.
                exact_plan::Opcode::Some | Unwrap => {}
                Map | Filter => {
                    // Callback locals and their result belong to the list.
                    reader.bytes(operand.checked_sub(reader.position())?).ok()?;
                    *t.stack.last_mut()? = Operand::Unknown;
                }
                StoreSlot if writer == Some(arg as u32) => {
                    let choices = self.pop(p, &mut t);
                    self.charge(choices.len())?;
                    output.extend(choices.iter().map(|(v, _)| (v.clone(), false)));
                }
                StoreSlot | Pop => {
                    t.stack.pop()?;
                }
                Return if writer.is_none() && reader.is_empty() => {
                    let choices = self.pop(p, &mut t);
                    self.charge(choices.len())?;
                    output.extend_from_slice(&choices);
                    return (fixed && choices.len() == 1 && (!FIXED || t.joined)).then_some(());
                }
                Command | Send | Refresh | MoreResource | RetryResource => t.stack.clear(),
                _ => {
                    // An unknown result consumes only its own operands.
                    let arity = match op {
                        Add | Sub | Mul | Div | Rem | Eq | Ne | Lt | Le | Gt | Ge | Concat => 2,
                        Field | Neg | Not => 1,
                        Call => Stdlib::from_wire(arg as u8)?.arity(),
                        List => operand,
                        NativeProps => operand.checked_mul(2)?,
                        Record => p.type_(exact_plan::TypesId(arg as u32)).fields.len as usize,
                        _ => 0,
                    };
                    t.stack.truncate(depth.checked_sub(arity)?);
                    t.stack.push(Operand::Unknown);
                }
            }
            fixed = false;
        }
        None
    }

    // Bound total copying and mapping by the size of the wire. Running out
    // leaves the expression open, never a closed set of partial alternatives.
    fn merge(&mut self, into: &mut Candidates, other: Candidates) -> Option<()> {
        if into.is_empty() {
            *into = other;
        } else if !other.is_empty() && !Rc::ptr_eq(into, &other) {
            let mut seen = alloc::collections::BTreeSet::new();
            let mut merged = Vec::new();
            for (v, initial) in into.iter().chain(other.iter()) {
                self.charge(1 + v.text_len() / 32)?;
                if seen.insert((v.as_str(), v.as_number().map(f64::to_bits), *initial)) {
                    merged.push((v.clone(), *initial));
                }
            }
            *into = Rc::new(merged);
        }
        Some(())
    }

    fn map(
        &mut self,
        input: Candidates,
        extra: usize,
        fixed_initial: bool,
        f: impl Fn(&Value) -> Option<Value>,
    ) -> Option<Operand> {
        self.charge(input.len())?;
        input
            .iter()
            .map(|(v, initial)| {
                // Charge long text in 32-byte blocks before allocating the result.
                self.charge((v.text_len() + extra) / 32)?;
                Some((f(v)?, fixed_initial && *initial))
            })
            .collect::<Option<Vec<_>>>()
            .map(|values| Operand::Ready(Rc::new(values)))
    }

    fn step(&mut self, t: &mut Template, p: &Plan, op: exact_plan::Opcode, arg: u64) -> Option<()> {
        use exact_plan::Opcode::{BindLocal, Call, Concat, DropLocal, LoadLocal, Neg, Number, Str};
        let value = match op {
            BindLocal => {
                Rc::make_mut(&mut t.locals).push(t.stack.pop().unwrap_or_default());
                return Some(());
            }
            DropLocal => {
                Rc::make_mut(&mut t.locals).pop()?;
                return Some(());
            }
            LoadLocal => t.locals.get(arg as usize)?.clone(),
            Str => {
                let text = p.strings.get(arg as usize)?;
                self.charge(text.len() / 32)?;
                Operand::Ready(Rc::new(vec![(Value::str(text), true)]))
            }
            Number => Operand::Ready(Rc::new(vec![(Value::Number(f64::from_bits(arg)), true)])),
            Neg => {
                let input = self.pop(p, t);
                self.map(input, 0, true, |v| Some(Value::Number(-v.as_number()?)))?
            }
            Call if arg == Stdlib::ToString as u64 => {
                let input = self.pop(p, t);
                self.map(input, 0, true, exact_core_eval::calls::text_of)?
            }
            Concat => {
                t.joined = true;
                let right = self.pop(p, t);
                let left = self.pop(p, t);
                use exact_core_eval::strings::join_text;
                if let [(prefix, init)] = left.as_slice() {
                    let text = prefix.as_str()?;
                    self.map(right, text.len(), *init, |v| join_text(text, v.as_str()?))?
                } else if let [(suffix, init)] = right.as_slice() {
                    let text = suffix.as_str()?;
                    self.map(left, text.len(), *init, |v| join_text(v.as_str()?, text))?
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        t.stack.push(value);
        Some(())
    }
}

#[cfg(test)]
#[path = "../../tests/fixtures/height_reads.rs"]
mod tests;
