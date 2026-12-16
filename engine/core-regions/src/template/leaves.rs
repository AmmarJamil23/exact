//! A direct, stateless style leaf keeps the fields whose only inputs
//! are its unchanged item and position in the collection (LLP 1190 C9.2).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

pub struct Styles<'a> {
    region: u32,
    fields: &'a [(Field, (BindingsId, Body))],
    dynamic: Vec<usize>,
    scratch: exact_core_eval::Scratch,
}

impl Forest {
    /// True if only the item and its ordinal can affect a field.
    pub fn invariant(body: &[u8]) -> bool {
        let mut r = exact_plan::bytes::Reader::new(body);
        while let Ok((op, arg)) = exact_core_eval::instruction(&mut r) {
            match op {
                Opcode::Number
                | Opcode::Str
                | Opcode::Bool
                | Opcode::None
                | Opcode::Unit
                | Opcode::Field
                | Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Neg
                | Opcode::Rem => (),
                Opcode::LoadItem | Opcode::LoadIndex if arg[0] == 0 => (),
                Opcode::Return => return r.is_empty(),
                _ => return false,
            }
        }
        false
    }

    pub fn retained_styles(&self, region: u32, p: &Plan) -> Option<Styles<'_>> {
        let arm = p.regions.get(region as usize)?.arms.iter().next()?.0;
        let [(_, Site::Node(id))] = self.tree.children(Group::Arm(arm)) else {
            return None;
        };
        if self.scoped(arm as usize)
            || !self.tree.children(Group::Node(*id)).is_empty()
            || !p.node(NodesId(*id)).handlers.is_empty()
            || !p.theme.is_empty()
        {
            return None;
        }
        let fields = self.nodes.fields(*id)?;
        let mut dynamic = Vec::new();
        let mut layout = false;
        for (i, (field, (bid, _))) in fields.iter().enumerate() {
            if !matches!(field, Field::Style(..) | Field::HostStyle(_)) {
                return None;
            }
            if !Self::invariant(p.code(p.binding(*bid).expr)) {
                layout |= matches!(field, Field::Style(..));
                dynamic.push(i);
            }
        }
        layout.then_some(Styles {
            region,
            fields,
            dynamic,
            scratch: exact_core_eval::Scratch::default(),
        })
    }
}

impl Styles<'_> {
    /// Prepare once when a presenter requests projected positions.
    pub fn row_numbers(&self, p: &Plan) -> Vec<(BindingsId, exact_core_eval::RowNumber)> {
        self.dynamic
            .iter()
            .filter_map(|&i| {
                let (id, body) = &self.fields[i].1;
                let number = exact_core_eval::row_number(p.code(p.binding(*id).expr), body)?;
                Some((*id, number))
            })
            .collect()
    }

    /// The presenter already validated the original positions. Every
    /// prepared expression starts by reading the group's only input.
    pub fn prepared_row(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        item: &Value,
        index: usize,
        numbers: &[(BindingsId, exact_core_eval::RowNumber)],
        values: &mut Vec<f64>,
    ) -> Result<bool, Trap> {
        let mut frame = super::super::Item::row(scope, Some(self.region), item, index);
        for (id, number) in numbers {
            let value = number(p, &mut frame, item).map_err(|e| e.at(ReadSite::Binding(*id)))?;
            let Value::Number(value) = value else {
                return Ok(false);
            };
            values.push(value);
        }
        Ok(true)
    }

    /// Numeric changes preserve the receipt for the row's rendered bytes.
    /// A different representation needs the ordinary render and budget check.
    pub fn refresh(
        &mut self,
        p: &Plan,
        scope: &mut dyn Scope,
        item: &Value,
        index: usize,
        fields: &[(Field, Option<Value>)],
        values: &mut Vec<f64>,
        numbers: &[(BindingsId, exact_core_eval::RowNumber)],
    ) -> Result<bool, Trap> {
        if fields.len() != self.fields.len() {
            return Ok(false);
        }
        let mut frame = super::super::Item::row(scope, Some(self.region), item, index);
        for &i in &self.dynamic {
            let (field, (bid, body)) = &self.fields[i];
            if fields[i].0 != *field || !matches!(fields[i].1, Some(Value::Number(_))) {
                return Ok(false);
            }
            let value = match numbers.iter().find(|(id, _)| id == bid) {
                Some((_, number)) => number(p, &mut frame, item),
                None => self.scratch.run(body, p, &mut frame),
            }
            .map_err(|e| e.at(ReadSite::Binding(*bid)))?;
            let Value::Number(number) = exact_core_eval::one_nan(value) else {
                return Ok(false);
            };
            values.push(number);
        }
        Ok(true)
    }

    /// The order of the numbers appended by each successful refresh.
    pub fn bindings(&self) -> impl ExactSizeIterator<Item = (usize, Field)> + '_ {
        self.dynamic.iter().map(|&i| (i, self.fields[i].0))
    }
}

impl Forest {
    /// With fixed items and ordinals, only root styles can change. Each
    /// child and handler stays in the same item frame.
    pub fn row_styles(&self, region: u32, p: &Plan) -> Option<Styles<'_>> {
        let r = p.regions.get(region as usize)?;
        let arm = r.arms.iter().next()?.0;
        if r.kind != RegionKind::Each
            || !self.initializers[arm as usize].is_empty()
            || !p.theme.is_empty()
        {
            return None;
        }
        let [(_, Site::Node(root))] = self.tree.children(Group::Arm(arm)) else {
            return None;
        };
        let children = self.tree.children(Group::Node(*root));
        if children.is_empty() {
            return None;
        }
        for (_, site) in children {
            let Site::Node(child) = site else {
                return None;
            };
            if !self.tree.children(Group::Node(*child)).is_empty() {
                return None;
            }
            for (_, (bid, _)) in self.nodes.fields(*child)? {
                if reads_slot(p.code(p.binding(*bid).expr))? {
                    return None;
                }
            }
        }
        let fields = self.nodes.fields(*root)?;
        let mut dynamic = Vec::new();
        for (i, (field, (bid, _))) in fields.iter().enumerate() {
            if reads_slot(p.code(p.binding(*bid).expr))? {
                if !matches!(field, Field::Style(..) | Field::HostStyle(_)) {
                    return None;
                }
                dynamic.push(i);
            }
        }
        (!dynamic.is_empty()).then_some(Styles {
            region,
            fields,
            dynamic,
            scratch: exact_core_eval::Scratch::default(),
        })
    }
}

// Check both arms. Admit only pure operations on constants, the current
// item and index, and the slots captured by this evaluation.
fn reads_slot(code: &[u8]) -> Option<bool> {
    let mut r = exact_plan::bytes::Reader::new(code);
    let mut slot = false;
    while let Ok((op, arg)) = exact_core_eval::instruction(&mut r) {
        match op {
            Opcode::Number
            | Opcode::Str
            | Opcode::Bool
            | Opcode::Unit
            | Opcode::None
            | Opcode::Field
            | Opcode::Eq
            | Opcode::Concat
            | Opcode::JumpIfFalse
            | Opcode::Jump => (),
            Opcode::LoadIndex | Opcode::LoadItem if arg[0] == 0 => (),
            Opcode::Call if arg[0] == exact_plan::Stdlib::ToString as u64 => (),
            Opcode::LoadSlot => slot = true,
            Opcode::Return => return r.is_empty().then_some(slot),
            _ => return None,
        }
    }
    None
}

impl Styles<'_> {
    /// Count the bindings tried, including the first mismatch or trap.
    /// Ordinary evaluation then determines charges and error locations.
    pub fn unchanged(
        &mut self,
        p: &Plan,
        scope: &mut dyn Scope,
        context: &Context<Value>,
        item: &Value,
        index: usize,
        previous: &[(Field, Option<Value>)],
    ) -> (bool, usize) {
        let mut frame = super::super::Item {
            context: context.clone(),
            ..super::super::Item::row(scope, Some(self.region), item, index)
        };
        let mut checked = 0;
        for &i in &self.dynamic {
            let (field, (_, body)) = &self.fields[i];
            let Some((held, Some(old))) = previous.get(i) else {
                return (false, checked);
            };
            checked += 1;
            let value = self.scratch.run(body, p, &mut frame);
            if held != field || !value.is_ok_and(|v| exact_core_eval::equivalent(old, &v)) {
                return (false, checked);
            }
        }
        (true, checked)
    }
}
