//! Contract text rows at a keyed scene parent.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;
pub mod template;
use exact_core_eval::{Scope, Step, Trap};
use exact_plan::{Plan, Value};
#[derive(Clone, Copy)]
struct Region<B = template::ExecBody> {
    subject: B,
    key: Option<B>,
    /// The subject is computed in place, where no slot or derive has refused a number
    /// that is not finite: its NaNs are made the one NaN before its items are retained.
    computed: bool,
}
pub use exact_core::keyed::text::{attach, find, role, views};
pub type Row = exact_core::keyed::text::Row<Value>;
use exact_core::{layout_seam::Constraints, CoreFault, SlotId, Turn};
pub fn mount(turn: &mut Turn<'_>, space: Constraints, rows: Vec<Row>) -> Result<SlotId, CoreFault> {
    exact_core::keyed::text::mount(turn, space, rows, Value::text)
}
pub fn reconcile(turn: &mut Turn<'_>, parent: SlotId, rows: Vec<Row>) -> Result<(), CoreFault> {
    exact_core::keyed::text::reconcile(turn, parent, rows, Value::text)
}
use alloc::collections::{BTreeMap, BTreeSet};
use exact_plan::{Opcode, SlotsId};

// A window subscribes to captured slots even when a component or a fill
// supplies the value before the read reaches the enclosing item.
fn read_slot(
    context: &exact_core::keyed::instances::Context<Value>,
    outer: &mut dyn Scope,
    track_owned: bool,
    id: SlotsId,
    pc: usize,
) -> Result<Value, Trap> {
    let Some(value) = context.render_slot(id.0) else {
        return outer.slot(id, pc);
    };
    if track_owned {
        if let Some(reads) = outer.reads() {
            reads.insert(id.0 as usize);
        }
    }
    Ok(value.clone())
}

pub(crate) struct Item<'a> {
    region: Option<u32>,
    value: Option<&'a Value>,
    index: Option<usize>,
    outer: &'a mut dyn Scope,
    context: exact_core::keyed::instances::Context<Value>,
    initializing: BTreeMap<u32, Value>,
    track_owned: bool,
    forward_siblings: bool,
    track: Option<&'a dyn Fn(template::WindowRead)>,
}
impl<'a> Item<'a> {
    fn inputs(
        context: &exact_core::keyed::instances::Context<Value>,
        outer: &'a mut dyn Scope,
        track: Option<&'a dyn Fn(template::WindowRead)>,
    ) -> Self {
        Self {
            region: None,
            value: None,
            index: None,
            outer,
            context: context.clone(),
            initializing: Default::default(),
            track_owned: true,
            forward_siblings: false,
            track,
        }
    }

    fn row(outer: &'a mut dyn Scope, region: Option<u32>, value: &'a Value, index: usize) -> Self {
        Self {
            index: Some(index),
            ..Self::branch(outer, region, Some(value))
        }
    }

    fn branch(outer: &'a mut dyn Scope, region: Option<u32>, value: Option<&'a Value>) -> Self {
        Self {
            region,
            value,
            index: None,
            outer,
            context: Default::default(),
            initializing: BTreeMap::new(),
            track_owned: false,
            forward_siblings: false,
            track: None,
        }
    }

    fn forwards_payload(&self) -> bool {
        if self.region.is_some() {
            return false;
        }
        if let Some(record) = self.track {
            record(template::WindowRead::Enclosing);
        }
        true
    }
}
// Lexical frames resolve props, slots and payloads locally. All other
// dependencies belong to the same outer graph and read set.
macro_rules! forward_reads {
    ($outer:ident $(, $before:ident)?) => {
        fn derive(&mut self, id: u32, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.derive(id, pc)
        }
        fn resource(
            &mut self,
            index: u32,
            part: exact_core_eval::ResourcePart,
            pc: usize,
        ) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.resource(index, part, pc)
        }
        fn mutation(&mut self, index: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.mutation(index, failed, pc)
        }
        fn resource_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.resource_failure(index, pc)
        }
        fn mutation_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.mutation_failure(index, pc)
        }
        fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>> {
            self.$outer.executable(id)
        }
        fn clock(&mut self) -> Option<f64> {
            $(self.$before();)?
            self.$outer.clock()
        }
        fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
            $(self.$before();)?
            self.$outer.routes()
        }
        fn refuse(&mut self, intent: &str, message: &str) {
            $(self.$before();)?
            self.$outer.refuse(intent, message)
        }
        fn reads(&mut self) -> Option<&mut alloc::collections::BTreeSet<usize>> {
            $(self.$before();)?
            self.$outer.reads()
        }
    };
}
pub(crate) use forward_reads;

impl Scope for Item<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        let value = match self.context.component_prop(derive) {
            Some(value) => Some(value.clone()),
            None => self.outer.component_prop(plan, derive, pc, depth)?,
        };
        if let (Some(_), Some(record)) = (&value, self.track) {
            record(template::WindowRead::Prop(derive));
        }
        Ok(value)
    }
    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        if let Some(v) = self.initializing.get(&id.0) {
            return Ok(v.clone());
        }
        read_slot(&self.context, self.outer, self.track_owned, id, pc)
    }
    crate::forward_reads!(outer);
    fn siblings(
        &mut self,
    ) -> Option<(
        &mut exact_core::keyed::tree::Siblings<Value>,
        &mut BTreeSet<usize>,
    )> {
        self.forward_siblings
            .then(|| self.outer.siblings())
            .flatten()
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        if self.region.is_none() {
            return self.outer.cut(region);
        }
        if region.is_some() && self.region == region {
            Some(0)
        } else {
            self.outer.cut(region)?.checked_add(1)
        }
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.bound(depth, pc);
        }
        if depth == 0 {
            self.value
                .filter(|_| self.index.is_none())
                .cloned()
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.bound(depth - 1, pc)
        }
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.item(depth, pc);
        }
        if depth == 0 {
            self.value
                .filter(|_| self.index.is_some())
                .cloned()
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.item(depth - 1, pc)
        }
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.index(depth, pc);
        }
        if depth == 0 {
            self.index
                .map(|i| Value::Number(i as f64))
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.index(depth - 1, pc)
        }
    }
}
// A cached argument or a kept row records its own reads and contributes them to its caller.
fn finish_reads(scope: &mut dyn Scope, prior: Option<BTreeSet<usize>>) -> BTreeSet<usize> {
    let (Some(cells), Some(prior)) = (scope.reads(), prior) else {
        return BTreeSet::new();
    };
    let reads = core::mem::replace(cells, prior);
    cells.extend(&reads);
    reads
}

pub(crate) enum Props {
    Captured(alloc::rc::Rc<[Value]>),
    Lazy {
        args: alloc::rc::Rc<[template::ExecBody]>,
        cache: Vec<Option<(Value, BTreeSet<usize>)>>,
    },
}

/// Lexical frame of one mounted `component_uses` occurrence (`LLP 1243.002` D2):
/// anchors `cut(Some(carrier_region))` to depth 0, resolves `def.props` placeholders
/// from the captured prop values (or by lazily evaluating caller argument expressions in `outer`),
/// and resolves def-local slots from `context` (or `initializing` during first-render slot init).
pub(crate) struct ComponentFrame<'a> {
    pub(crate) carrier_region: u32,
    pub(crate) props_start: u32,
    pub(crate) props: Props,
    pub(crate) context: exact_core::keyed::instances::Context<Value>,
    pub(crate) initializing: BTreeMap<u32, Value>,
    pub(crate) outer: &'a mut dyn Scope,
    pub(crate) track_owned: bool,
    pub(crate) forward_siblings: bool,
}

impl ComponentFrame<'_> {
    pub(crate) fn take_cache(&mut self) -> Option<Vec<Option<(Value, BTreeSet<usize>)>>> {
        match &mut self.props {
            Props::Lazy { cache, .. } if cache.capacity() > 0 => Some(core::mem::take(cache)),
            _ => None,
        }
    }
}

impl Scope for ComponentFrame<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        let Some(index) = derive.checked_sub(self.props_start) else {
            return self.outer.component_prop(plan, derive, pc, depth);
        };
        let index = index as usize;
        match &mut self.props {
            Props::Captured(values) if index < values.len() => Ok(Some(values[index].clone())),
            Props::Lazy { args, cache } if index < args.len() => {
                if let template::ExecBody::Literal(code) = &args[index] {
                    return Ok(Some(template::eval_literal(plan, *code)?));
                }
                if cache.len() < args.len() {
                    cache.resize_with(args.len(), || None);
                }
                // A header, key and row can share the value but subscribe separately.
                if let Some((value, reads)) = &cache[index] {
                    if let Some(cells) = self.outer.reads() {
                        cells.extend(reads);
                    }
                    return Ok(Some(value.clone()));
                }
                if depth >= 64 {
                    return Err(Trap::CallDepth { pc });
                }
                let prior = self.outer.reads().map(core::mem::take);
                let value = match &args[index] {
                    template::ExecBody::Literal(code) => template::eval_literal(plan, *code),
                    template::ExecBody::Direct(op) => op.run(
                        plan,
                        &mut Item::inputs(&self.context, self.outer, None),
                        depth + 1,
                    ),
                    template::ExecBody::Steps(steps) => exact_core_eval::run_at_depth(
                        steps,
                        plan,
                        &mut Item::inputs(&self.context, self.outer, None),
                        depth + 1,
                    ),
                };
                let reads = finish_reads(self.outer, prior);
                let value = value?;
                cache[index] = Some((value.clone(), reads));
                Ok(Some(value))
            }
            _ => self.outer.component_prop(plan, derive, pc, depth),
        }
    }
    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        if let Some(v) = self.initializing.get(&id.0) {
            return Ok(v.clone());
        }
        read_slot(&self.context, self.outer, self.track_owned, id, pc)
    }
    crate::forward_reads!(outer);
    fn siblings(
        &mut self,
    ) -> Option<(
        &mut exact_core::keyed::tree::Siblings<Value>,
        &mut BTreeSet<usize>,
    )> {
        self.forward_siblings
            .then(|| self.outer.siblings())
            .flatten()
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        if region == Some(self.carrier_region) {
            Some(0)
        } else {
            self.outer.cut(region)?.checked_add(1)
        }
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth == 0 {
            Err(Trap::BadScope { pc, depth })
        } else {
            self.outer.bound(depth - 1, pc)
        }
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth == 0 {
            Err(Trap::BadScope { pc, depth })
        } else {
            self.outer.item(depth - 1, pc)
        }
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth == 0 {
            Err(Trap::BadScope { pc, depth })
        } else {
            self.outer.index(depth - 1, pc)
        }
    }
}

/// The bytes every row of one candidate materializes, together.
struct Budget(usize);
impl Budget {
    fn charge_pc(&mut self, bytes: usize, pc: usize) -> Result<(), Trap> {
        self.0 = self.0.saturating_add(bytes);
        if self.0 > exact_plan::strings::MAX_STRING {
            return Err(Trap::ValueTooLarge { pc });
        }
        Ok(())
    }
}

pub(crate) struct Run<'a, 'h> {
    scratch: exact_core_eval::Scratch,
    budget: Budget,
    hook: &'a mut template::Hook<'h>,
}

impl<'a, 'h> Run<'a, 'h> {
    fn new(hook: &'a mut template::Hook<'h>) -> Self {
        Self {
            scratch: Default::default(),
            budget: Budget(0),
            hook,
        }
    }

    fn usage(&self, rows: usize) -> (usize, usize, usize) {
        (
            rows,
            self.budget.0,
            self.hook.as_deref().map_or(0, template::Sole::outer_bytes),
        )
    }

    fn charge(&mut self, p: &Plan, bytes: usize, pc: usize) -> Result<(), Trap> {
        self.budget.charge_pc(bytes, pc)?;
        if let Some(keep) = self.hook.as_deref_mut() {
            keep.charge_outer(p, bytes)?;
        }
        Ok(())
    }

    fn caller<'s>(
        &self,
        context: &'s exact_core::keyed::instances::Context<Value>,
        base: &'s mut dyn Scope,
    ) -> template::CallerScope<'s> {
        template::CallerScope {
            context,
            base,
            track_owned: self
                .hook
                .as_deref()
                .is_some_and(template::Sole::tracks_owned),
        }
    }

    fn record_row(
        &mut self,
        scope: &mut dyn Scope,
        prior: Option<BTreeSet<usize>>,
        watch: Option<u32>,
        body: Option<&template::ExecBody>,
        value: &Value,
    ) {
        if let (Some(r), Some(body)) = (watch, body) {
            if let Some(slot) = self.hook.as_deref_mut().and_then(|k| k.row_style(r)) {
                template::RowStyle::capture(slot, scope, prior, body, value);
                return;
            }
        }
        if let (Some(reads), Some(prior)) = (scope.reads(), prior) {
            reads.extend(prior);
        }
    }

    fn reuse(
        &mut self,
        scope: &mut dyn Scope,
        position: usize,
        path: &str,
        rows: usize,
        guard_unchanged: bool,
    ) -> bool {
        let (parts, reads) = scope.siblings().unwrap();
        let bytes = parts.begin(
            position,
            path,
            reads,
            self.usage(rows),
            exact_plan::strings::MAX_STRING - self.budget.0,
            guard_unchanged,
            |outer| {
                self.hook
                    .as_deref_mut()
                    .is_none_or(|h| h.retain(path, outer))
            },
        );
        if let Some(bytes) = bytes {
            self.budget.0 += bytes;
        }
        bytes.is_some()
    }

    fn finish(&self, scope: &mut dyn Scope, position: usize, rows: usize, first_else: bool) {
        let (parts, reads) = scope.siblings().unwrap();
        parts.finish(position, reads, self.usage(rows), first_else);
    }
}
impl Region {
    /// The subject as its items and payload are retained (LLP 1190 C10).
    fn subject(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        scratch: &mut exact_core_eval::Scratch,
    ) -> Result<Value, Trap> {
        let subject = self.subject.run_with_scratch(p, scope, scratch)?;
        Ok(if self.computed {
            exact_core_eval::one_nan(subject)
        } else {
            subject
        })
    }
    #[allow(clippy::too_many_arguments)]
    fn visit(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        (region, path, watch_row): (u32, &str, Option<u32>),
        run: &mut Run<'_, '_>,
        mut emit: impl FnMut(usize, String, &mut Item<'_>, &mut Run<'_, '_>) -> Result<(), Trap>,
    ) -> Result<(), Trap> {
        let watch = watch_row.filter(|_| {
            self.key.is_none()
                && p.regions[region as usize].kind == exact_plan::RegionKind::When
                && !matches!(self.subject, template::ExecBody::Literal(_))
        });
        let mut prior = watch.and_then(|_| scope.reads().map(core::mem::take));
        let subject = self
            .subject(p, scope, &mut run.scratch)
            .inspect_err(|_| run.record_row(scope, prior.take(), None, None, &Value::Unit))?;
        let mismatch = Trap::TypeMismatch {
            pc: self.subject.return_pc(),
            op: Opcode::Return,
        };
        let Some(key) = self.key.as_ref() else {
            let (branch, value) = match p.regions[region as usize].kind {
                exact_plan::RegionKind::Match => match &subject {
                    Value::Option(some) => (usize::from(some.is_none()), some.as_deref()),
                    _ => return Err(mismatch),
                },
                _ => {
                    let Some(cond) = subject.as_bool() else {
                        run.record_row(scope, prior.take(), None, None, &Value::Unit);
                        return Err(mismatch);
                    };
                    run.record_row(scope, prior.take(), watch, Some(&self.subject), &subject);
                    (usize::from(!cond), None)
                }
            };
            let prefix = template::address(path, if branch == 0 { "0" } else { "1" });
            return emit(
                branch,
                prefix,
                &mut Item::branch(scope, Some(region), value),
                run,
            );
        };
        let Value::List(items) = subject else {
            return Err(mismatch);
        };
        // Every key is validated before any row is initialized, as the kept rows and the
        // current engine validate them: a later row's refused key is the turn's refusal.
        let mut repeats = KeyCounter::with_capacity(items.len());
        let mut key_buf = String::new();
        let mut identities = Vec::with_capacity(items.len());
        let split = scope.siblings().is_some();
        let key_pc = key.return_pc();
        for (index, value) in items.iter().enumerate() {
            let mut frame = Item::row(scope, Some(region), value, index);
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut run.budget, &mut run.scratch)?;
            if let Some(keep) = run.hook.as_deref_mut() {
                keep.charge_outer(p, bytes)?;
            }
            typed_into(key_pc, &raw, &mut key_buf)?;
            let occ = repeats.next_occurrence(&key_buf);
            identities.push(template::address_numbered(path, occ, &key_buf));
        }
        if split {
            let (parts, _) = scope.siblings().unwrap();
            parts.occurrences(&identities, &items, exact_core_eval::equivalent);
        }
        for ((index, value), prefix) in items.iter().enumerate().zip(identities) {
            let mut frame = Item::row(scope, Some(region), value, index);
            emit(0, prefix, &mut frame, run)?;
        }
        Ok(())
    }
    /// An item's key, with the bytes it charges.
    fn raw(
        &self,
        key: &template::ExecBody,
        p: &Plan,
        frame: &mut dyn Scope,
        budget: &mut Budget,
        scratch: &mut exact_core_eval::Scratch,
    ) -> Result<(Value, usize), Trap> {
        let raw = key.run_with_scratch(p, frame, scratch)?;
        let bytes = raw.text_len().saturating_add(24);
        budget.charge_pc(bytes, key.return_pc())?;
        Ok((raw, bytes))
    }
    /// Evaluate `occurrences` for a keyed region, emitting `runs: Some(...)` for pure
    /// end-only appends, prepends, or end-trims when every kept key is unique and depends
    /// only on its item. Falls back to the full `keys` walk on any duplicate or general edit.
    fn occurrences_with_runs(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
    ) -> Result<template::Occurrences, Trap> {
        let mut scratch = exact_core_eval::Scratch::default();
        let subject = self.subject(p, scope, &mut scratch)?;
        let mismatch = Trap::TypeMismatch {
            pc: self.subject.return_pc(),
            op: Opcode::Return,
        };
        let (Value::List(items), Some(key)) = (subject, self.key.as_ref()) else {
            return Err(mismatch);
        };
        if let Some(old_len) = kept.unique_len(false) {
            if old_len > 0
                && items.len() != old_len
                && template::delivered::own_item_only(&p.code_at(p.regions[region as usize].key))
            {
                if let Some(fast) =
                    self.try_end_runs(&items, key, p, scope, region, kept, old_len)?
                {
                    return Ok(fast);
                }
            }
        }
        let mut keyed = Vec::new();
        let total = items.len();
        // The typed keys of the items before the first that differs from the kept order,
        // each the identity kept at its index.
        let mut repeats: Option<KeyCounter> = None;
        let mut key_buf = String::new();
        let mut budget = Budget(0);
        let key_pc = key.return_pc();
        for (index, value) in items.iter().enumerate() {
            if repeats.is_none() {
                if let Some(bytes) = kept.stands(index, value) {
                    budget.charge_pc(bytes, key_pc)?;
                    continue;
                }
            }
            let mut frame = Own {
                frame: Item::row(scope, Some(region), value, index),
                beyond: core::cell::Cell::new(false),
            };
            // A key is charged as it is read, before its type is checked, as a whole
            // render charges it: a key that crosses the budget and is not a key at all
            // refuses for its size.
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut budget, &mut scratch)?;
            let own = !frame.beyond.get();
            let identity = match &mut repeats {
                None => match kept.identity(index, &raw) {
                    Some(identity) => identity,
                    None => {
                        let counts =
                            KeyCounter::seeded((0..index).map(|before| kept.at(before)), total);
                        typed_into(key_pc, &raw, &mut key_buf)?;
                        numbered_from(&key_buf, repeats.insert(counts))
                    }
                },
                Some(repeats) => {
                    typed_into(key_pc, &raw, &mut key_buf)?;
                    numbered_from(&key_buf, repeats)
                }
            };
            if keyed.is_empty() {
                keyed.reserve(total - index);
            }
            keyed.push((
                index,
                template::Keyed {
                    identity,
                    key: raw,
                    item: value.clone(),
                    bytes,
                    own,
                },
            ));
        }
        Ok(template::Occurrences {
            len: total,
            keyed,
            runs: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn end_run_keys(
        &self,
        slice: &[Value],
        base: usize,
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        budget: &mut Budget,
    ) -> Result<Option<Vec<(usize, template::Keyed)>>, Trap> {
        let delta = slice.len();
        let mut keyed = Vec::with_capacity(delta);
        let mut seen = (delta > 8).then(|| KeyCounter::with_capacity(delta));
        let mut key_buf = String::new();
        let mut scratch = exact_core_eval::Scratch::default();
        let key_pc = key.return_pc();
        for (offset, value) in slice.iter().enumerate() {
            let index = base + offset;
            let mut frame = Own {
                frame: Item::row(scope, Some(region), value, index),
                beyond: core::cell::Cell::new(false),
            };
            let (raw, bytes) = self.raw(key, p, &mut frame, budget, &mut scratch)?;
            let own = !frame.beyond.get();
            typed_into(key_pc, &raw, &mut key_buf)?;
            let dup = kept.identity_index(&key_buf).is_some()
                || match &mut seen {
                    Some(set) => set.next_occurrence(&key_buf) > 0,
                    None => keyed
                        .iter()
                        .any(|(_, k): &(usize, template::Keyed)| k.identity == key_buf),
                };
            if dup {
                return Ok(None);
            }
            keyed.push((
                index,
                template::Keyed {
                    identity: key_buf.clone(),
                    key: raw,
                    item: value.clone(),
                    bytes,
                    own,
                },
            ));
        }
        Ok(Some(keyed))
    }

    #[allow(clippy::too_many_arguments)]
    fn append_keys(
        &self,
        suffix: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        old_len: usize,
        mut budget: Budget,
    ) -> Result<Option<template::Occurrences>, Trap> {
        let Some(keyed) =
            self.end_run_keys(suffix, old_len, key, p, scope, region, kept, &mut budget)?
        else {
            return Ok(None);
        };
        let delta = suffix.len();
        Ok(Some(template::Occurrences {
            len: old_len + delta,
            keyed,
            runs: (delta > 0).then(|| vec![(0, 0, old_len)]),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn try_end_runs(
        &self,
        items: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        old_len: usize,
    ) -> Result<Option<template::Occurrences>, Trap> {
        let new_len = items.len();
        if new_len == 0 {
            return Ok(None);
        }
        let key_pc = key.return_pc();
        if new_len > old_len {
            let delta = new_len - old_len;
            // Pure append: `0..old_len` stand unchanged, `old_len..new_len` are fresh.
            if let Some(kept_bytes) = stands_bytes(kept, 0, &items[..old_len]) {
                let mut budget = Budget(0);
                budget.charge_pc(kept_bytes, key_pc)?;
                return self.append_keys(
                    &items[old_len..],
                    key,
                    p,
                    scope,
                    region,
                    kept,
                    old_len,
                    budget,
                );
            }
            // Pure prepend: `delta..new_len` stand unchanged, `0..delta` are fresh.
            if let Some(kept_bytes) = stands_bytes(kept, 0, &items[delta..]) {
                let mut budget = Budget(0);
                if let Some(keyed) =
                    self.end_run_keys(&items[..delta], 0, key, p, scope, region, kept, &mut budget)?
                {
                    budget.charge_pc(kept_bytes, key_pc)?;
                    return Ok(Some(template::Occurrences {
                        len: new_len,
                        keyed,
                        runs: Some(vec![(0, delta, old_len)]),
                    }));
                }
            }
        } else {
            // Pure pop_back (`0..new_len`) or pop_front (`delta..old_len`).
            for old_start in [0, old_len - new_len] {
                if let Some(kept_bytes) = stands_bytes(kept, old_start, items) {
                    Budget(0).charge_pc(kept_bytes, key_pc)?;
                    return Ok(Some(template::Occurrences {
                        len: new_len,
                        keyed: Vec::new(),
                        runs: Some(vec![(old_start, 0, new_len)]),
                    }));
                }
            }
        }
        Ok(None)
    }
}

/// A key's evaluation in its item's frame, noting whether it read anything but its own
/// item and index: a key that did not is a function of them alone.
struct Own<'a> {
    frame: Item<'a>,
    beyond: core::cell::Cell<bool>,
}
impl Own<'_> {
    fn outside(&self) {
        self.beyond.set(true);
    }
}
macro_rules! forward_outside {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            fn $name(&mut self, $($arg: $ty),*) -> $ret {
                self.outside();
                self.frame.$name($($arg),*)
            }
        )*
    };
}

impl Scope for Own<'_> {
    crate::forward_reads!(frame, outside);
    forward_outside! {
        component_prop(plan: &Plan, derive: u32, pc: usize, depth: usize) -> Result<Option<Value>, Trap>;
        slot(id: SlotsId, pc: usize) -> Result<Value, Trap>;
        store(slot: SlotsId, value: Value, pc: usize) -> Result<(), Trap>;
        demand(resource: usize, demand: exact_core_eval::Demand, pc: usize) -> Result<(), Trap>;
        send(index: usize, source: exact_plan::StrId, args: Vec<Value>, pc: usize) -> Result<(), Trap>;
    }
    fn param(&self, index: u16, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.param(index, pc)
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.bound(depth, pc)
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        self.frame.cut(region)
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth != 0 {
            self.outside();
        }
        self.frame.index(depth, pc)
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth != 0 {
            self.outside();
        }
        self.frame.item(depth, pc)
    }
}

#[inline]
fn write_key_identity(out: &mut String, raw: &Value) -> bool {
    match raw {
        Value::Number(n) if n.is_finite() => {
            out.push_str("n:");
            let n = if *n == 0. { 0. } else { *n };
            if (0.0..1_000_000_000_000_000.0).contains(&n) && (n as u64) as f64 == n {
                template::push_u64(out, n as u64);
            } else {
                use core::fmt::Write;
                let _ = write!(out, "{}", exact_num::Shortest(n));
            }
            true
        }
        Value::Bool(b) => {
            out.push_str(if *b { "b:true" } else { "b:false" });
            true
        }
        v if v.is_str() => {
            out.push_str("s:");
            out.push_str(v.text());
            true
        }
        _ => false,
    }
}

/// The same typed identity indexes a row at render time and locates it on reveal.
pub fn key_identity(raw: &Value) -> Option<String> {
    let mut out = String::new();
    write_key_identity(&mut out, raw).then_some(out)
}

pub(crate) fn typed_into(pc: usize, raw: &Value, out: &mut String) -> Result<(), Trap> {
    out.clear();
    if write_key_identity(out, raw) {
        return Ok(());
    }
    Err(match raw {
        Value::Number(_) => Trap::NonFiniteKey { pc },
        _ => Trap::TypeMismatch {
            pc,
            op: Opcode::Return,
        },
    })
}

fn stands_bytes(kept: &dyn template::Kept, old_start: usize, items: &[Value]) -> Option<usize> {
    let mut total = 0usize;
    for (i, item) in items.iter().enumerate() {
        total = total.saturating_add(kept.stands(old_start + i, item)?);
    }
    Some(total)
}

/// Open-addressed duplicate key counter backed by a single packed string buffer.
#[derive(Default)]
struct KeyCounter {
    bytes: String,
    entries: Vec<(u32, u32, usize)>,
    table: Vec<u32>,
}

impl KeyCounter {
    const EMPTY: u32 = u32::MAX;

    #[inline]
    fn hash(key: &str) -> u64 {
        key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    fn with_capacity(n: usize) -> Self {
        if n == 0 {
            return Self::default();
        }
        Self {
            bytes: String::with_capacity(n.saturating_mul(12)),
            entries: Vec::with_capacity(n),
            table: vec![Self::EMPTY; n.saturating_mul(2).next_power_of_two().max(8)],
        }
    }

    fn slot_mut(&mut self, key: &str) -> &mut usize {
        if (self.entries.len() + 1) * 2 > self.table.len() {
            let cap = (self.table.len() * 2).max(16);
            let mask = cap - 1;
            let mut table = vec![Self::EMPTY; cap];
            for (i, &(off, len, _)) in self.entries.iter().enumerate() {
                let mut slot =
                    Self::hash(&self.bytes[off as usize..(off + len) as usize]) as usize & mask;
                while table[slot] != Self::EMPTY {
                    slot = (slot + 1) & mask;
                }
                table[slot] = i as u32;
            }
            self.table = table;
        }
        let mask = self.table.len() - 1;
        let mut slot = Self::hash(key) as usize & mask;
        loop {
            let idx = self.table[slot];
            if idx == Self::EMPTY {
                let next = self.entries.len();
                self.entries
                    .push((self.bytes.len() as u32, key.len() as u32, 0));
                self.bytes.push_str(key);
                self.table[slot] = next as u32;
                return &mut self.entries[next].2;
            }
            let (off, len, _) = self.entries[idx as usize];
            if &self.bytes[off as usize..(off + len) as usize] == key {
                return &mut self.entries[idx as usize].2;
            }
            slot = (slot + 1) & mask;
        }
    }

    #[inline]
    fn next_occurrence(&mut self, key: &str) -> usize {
        let count = self.slot_mut(key);
        let current = *count;
        *count = current + 1;
        current
    }

    fn seeded<'a>(identities: impl Iterator<Item = &'a str>, est: usize) -> Self {
        let mut counts = Self::with_capacity(est);
        for identity in identities {
            let (text, min) = identity
                .strip_prefix('d')
                .and_then(|rest| rest.split_once(':'))
                .and_then(|(n, t)| Some((t, n.parse::<usize>().ok()? + 1)))
                .unwrap_or((identity, 1));
            let count = counts.slot_mut(text);
            *count = (*count).max(min);
        }
        counts
    }
}

/// A typed key's identity: itself at its first occurrence, numbered after.
fn numbered_from(text: &str, repeats: &mut KeyCounter) -> String {
    match repeats.next_occurrence(text) {
        0 => text.to_owned(),
        occurrence => format!("d{occurrence}:{text}"),
    }
}
pub mod mounted;
