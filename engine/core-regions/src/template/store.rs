//! Compact topology and lazy, deduplicated lowering storage for [`super::Forest`].
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use exact_core::keyed::schedule::{Group, Interval, Site};
use exact_core::{layout_seam::LayoutKind, scene_delta::Field};
use exact_core_eval::{run, Scope, Step, Trap};
use exact_plan::{BindingsId, Code, NodesId, Opcode, Plan, Value};

use super::components::{Call, ComponentScope};
use super::Lower;

pub(super) const LITERAL_BODY: u32 = u32::MAX;
pub(super) const NO_BODY: u32 = u32::MAX - 1;

const TAG_SHIFT: u32 = 30;
const ID_MASK: u32 = (1 << TAG_SHIFT) - 1;
const SCOPE_CAPTURED: u32 = 1 << 31;
const SCOPE_NONE_ARM: u32 = 0x7fff_ffff;

/// A [`Site`] packed into 4 bytes: 2 tag bits (`Branch`, `Use`, `Slot`, `Node`) + 30-bit id.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PackedSite(u32);

impl PackedSite {
    #[inline]
    fn pack(tag: u32, id: usize) -> Result<Self, &'static str> {
        if id > ID_MASK as usize {
            return Err("regions.container");
        }
        Ok(Self((tag << TAG_SHIFT) | (id as u32)))
    }

    #[inline]
    pub(super) fn unpack(self) -> Site {
        let id = self.0 & ID_MASK;
        match self.0 >> TAG_SHIFT {
            0 => Site::Branch(id),
            1 => Site::Use(id),
            2 => Site::Slot(id),
            _ => Site::Node(id),
        }
    }

    #[inline]
    fn order(self, p: &Plan) -> u32 {
        let id = (self.0 & ID_MASK) as usize;
        match self.0 >> TAG_SHIFT {
            0 => p.regions.at(id).order,
            1 => p.component_uses.at(id).order,
            2 => p.component_slots.at(id).order,
            _ => p.node(NodesId(id as u32)).order,
        }
    }
}

/// Compact CSR child index for nodes and arms, built in two passes without an intermediate row table.
pub(super) struct CompactTopology {
    node_offsets: Vec<u32>,
    arm_offsets: Vec<u32>,
    sites: Vec<PackedSite>,
    pub(super) root: Group,
}

impl CompactTopology {
    pub(super) fn from_plan(
        p: &Plan,
        span: Interval<u32>,
        skip_regions: &[bool],
    ) -> Result<Self, &'static str> {
        let outside = |arm: Option<exact_plan::ArmsId>, parent: Option<NodesId>, order: u32| {
            arm.is_none()
                && parent.map(|id| id.0) == Some(span.parent)
                && !span.contains(parent.map(|id| id.0), order)
        };
        let group_of =
            |arm: Option<exact_plan::ArmsId>, parent: Option<NodesId>| -> Option<Group> {
                parent
                    .map(|id| Group::Node(id.0))
                    .or_else(|| arm.map(|id| Group::Arm(id.0)))
            };

        let mut node_offsets = vec![0u32; p.nodes.len() + 1];
        let mut arm_offsets = vec![0u32; p.arms.len() + 1];
        let mut max_node = 0usize;
        let mut max_arm = 0usize;
        let mut bump = |group: Group| match group {
            Group::Node(id) => {
                let idx = id as usize;
                max_node = max_node.max(idx + 1);
                node_offsets[idx] += 1;
            }
            Group::Arm(id) => {
                let idx = id as usize;
                max_arm = max_arm.max(idx + 1);
                arm_offsets[idx] += 1;
            }
        };
        let check_place =
            |arm: Option<exact_plan::ArmsId>, parent: Option<NodesId>, tag: u32, idx: usize| {
                PackedSite::pack(tag, idx)?;
                if parent.is_some_and(|n| p.node(n).arm != arm) {
                    return Err("regions.container");
                }
                group_of(arm, parent).ok_or("regions.container")
            };

        for (i, r) in p.regions.iter().enumerate() {
            if !skip_regions.get(i).copied().unwrap_or(false) {
                let g = check_place(r.arm, r.parent, 0, i)?;
                bump(g);
            }
        }
        for (i, u) in p.component_uses.iter().enumerate() {
            if !outside(u.arm, u.parent, u.order) {
                let g = check_place(u.arm, u.parent, 1, i)?;
                bump(g);
            }
        }
        for (i, s) in p.component_slots.iter().enumerate() {
            let g = check_place(s.arm, s.parent, 2, i)?;
            bump(g);
        }
        for (i, n) in p.nodes.iter().enumerate() {
            if !outside(n.arm, n.parent, n.order) {
                if let Some(g) = group_of(n.arm, n.parent) {
                    PackedSite::pack(3, i)?;
                    bump(g);
                }
            }
        }

        node_offsets.truncate(max_node + 1);
        node_offsets.shrink_to_fit();
        arm_offsets.truncate(max_arm + 1);
        arm_offsets.shrink_to_fit();

        let mut cur = 0u32;
        for c in &mut node_offsets[..max_node] {
            let n = *c;
            *c = cur;
            cur += n;
        }
        node_offsets[max_node] = cur;
        let arm_base = cur;
        for c in &mut arm_offsets[..max_arm] {
            let n = *c;
            *c = cur;
            cur += n;
        }
        arm_offsets[max_arm] = cur;

        let mut sites = vec![PackedSite(0); cur as usize];
        let mut push = |group: Group, site: PackedSite| {
            let slot = match group {
                Group::Node(id) => &mut node_offsets[id as usize],
                Group::Arm(id) => &mut arm_offsets[id as usize],
            };
            sites[*slot as usize] = site;
            *slot += 1;
        };

        // Insert in exact table-then-row order so stable sort preserves equal-order ties.
        for (i, r) in p.regions.iter().enumerate() {
            if !skip_regions.get(i).copied().unwrap_or(false) {
                let g = group_of(r.arm, r.parent).unwrap();
                push(g, PackedSite((i as u32) & ID_MASK));
            }
        }
        for (i, u) in p.component_uses.iter().enumerate() {
            if !outside(u.arm, u.parent, u.order) {
                let g = group_of(u.arm, u.parent).unwrap();
                push(g, PackedSite((1 << TAG_SHIFT) | ((i as u32) & ID_MASK)));
            }
        }
        for (i, s) in p.component_slots.iter().enumerate() {
            let g = group_of(s.arm, s.parent).unwrap();
            push(g, PackedSite((2 << TAG_SHIFT) | ((i as u32) & ID_MASK)));
        }
        for (i, n) in p.nodes.iter().enumerate() {
            if !outside(n.arm, n.parent, n.order) {
                if let Some(g) = group_of(n.arm, n.parent) {
                    push(g, PackedSite((3 << TAG_SHIFT) | ((i as u32) & ID_MASK)));
                }
            }
        }

        if max_node > 0 {
            node_offsets.copy_within(0..max_node, 1);
            node_offsets[0] = 0;
        }
        if max_arm > 0 {
            arm_offsets.copy_within(0..max_arm, 1);
            arm_offsets[0] = arm_base;
        }

        for offsets in [&node_offsets, &arm_offsets] {
            for w in offsets.windows(2) {
                let (s, e) = (w[0] as usize, w[1] as usize);
                if e - s > 1 {
                    let slice = &mut sites[s..e];
                    if !slice
                        .windows(2)
                        .all(|pair| pair[0].order(p) <= pair[1].order(p))
                    {
                        slice.sort_by_key(|item| item.order(p));
                    }
                }
            }
        }

        Ok(Self {
            node_offsets,
            arm_offsets,
            sites,
            root: Group::Node(span.parent),
        })
    }

    #[inline]
    pub(super) fn children(&self, group: Group) -> &[PackedSite] {
        let (offsets, id) = match group {
            Group::Node(id) => (&self.node_offsets, id as usize),
            Group::Arm(id) => (&self.arm_offsets, id as usize),
        };
        if id + 1 < offsets.len() {
            &self.sites[offsets[id] as usize..offsets[id + 1] as usize]
        } else {
            &[]
        }
    }

    pub(super) fn descendants_with_uses(
        &self,
        arms: impl Fn(u32) -> core::ops::Range<u32>,
        use_arms: impl Fn(u32) -> (Option<u32>, Option<u32>),
    ) -> Result<Vec<u32>, &'static str> {
        let mut stack = vec![(self.root, 0u16)];
        let mut nodes = Vec::with_capacity(self.node_offsets.len().saturating_sub(1));
        let mut visited_arms: Vec<bool> = Vec::new();
        while let Some((group, depth)) = stack.pop() {
            if depth > 128 {
                return Err("regions.depth");
            }
            for &packed in self.children(group) {
                match packed.unpack() {
                    Site::Node(id) => {
                        nodes.push(id);
                        stack.push((Group::Node(id), depth + 1));
                    }
                    Site::Branch(id) => {
                        stack.extend(arms(id).map(|id| (Group::Arm(id), depth + 1)))
                    }
                    Site::Use(id) => {
                        let (def_arm, slot_arm) = use_arms(id);
                        for arm in [def_arm, slot_arm].into_iter().flatten() {
                            let idx = arm as usize;
                            if idx >= visited_arms.len() {
                                visited_arms.resize(idx + 1, false);
                            }
                            if !visited_arms[idx] {
                                visited_arms[idx] = true;
                                stack.push((Group::Arm(arm), depth + 1));
                            }
                        }
                    }
                    Site::Slot(_) => {}
                }
            }
        }
        Ok(nodes)
    }
}

/// Two-level sparse page index mapping `u32` IDs to dense entry indices in O(1).
pub(super) struct PagedIndex {
    pages: Vec<Option<Box<[u32; 256]>>>,
}

impl PagedIndex {
    const EMPTY: u32 = u32::MAX;

    pub(super) fn new() -> Self {
        Self { pages: Vec::new() }
    }

    #[inline]
    pub(super) fn get(&self, id: u32) -> Option<u32> {
        let page = (id >> 8) as usize;
        let v = self.pages.get(page)?.as_deref()?[(id & 255) as usize];
        (v != Self::EMPTY).then_some(v)
    }

    pub(super) fn insert(&mut self, id: u32, val: u32) {
        let page = (id >> 8) as usize;
        if page >= self.pages.len() {
            self.pages.resize_with(page + 1, || None);
        }
        let slot = self.pages[page].get_or_insert_with(|| Box::new([Self::EMPTY; 256]));
        slot[(id & 255) as usize] = val;
    }
}

/// Direct literal bytecode recognition and evaluation without lowering to `Vec<Step>`.
#[inline]
pub(super) fn literal_return_pc(bytes: &[u8]) -> Option<usize> {
    const RET: u8 = Opcode::Return as u8;
    const STR: u8 = Opcode::Str as u8;
    const NUM: u8 = Opcode::Number as u8;
    const BOOL: u8 = Opcode::Bool as u8;
    const UNIT: u8 = Opcode::Unit as u8;
    const NONE: u8 = Opcode::None as u8;
    match *bytes {
        [STR, _, _, _, _, RET] => Some(5),
        [NUM, _, _, _, _, _, _, _, _, RET] => Some(9),
        [BOOL, _, RET] => Some(2),
        [UNIT, RET] | [NONE, RET] => Some(1),
        _ => None,
    }
}

#[inline]
pub(crate) fn eval_literal(p: &Plan, bytes: &[u8]) -> Option<Result<(Value, usize), Trap>> {
    const RET: u8 = Opcode::Return as u8;
    const STR: u8 = Opcode::Str as u8;
    const NUM: u8 = Opcode::Number as u8;
    const BOOL: u8 = Opcode::Bool as u8;
    const UNIT: u8 = Opcode::Unit as u8;
    const NONE: u8 = Opcode::None as u8;
    match *bytes {
        [STR, a, b, c, d, RET] => {
            let id = u32::from_le_bytes([a, b, c, d]) as usize;
            Some(
                p.strings
                    .get(id)
                    .map(|s| (Value::str(s), 5))
                    .ok_or(Trap::Malformed { pc: 0 }),
            )
        }
        [NUM, b0, b1, b2, b3, b4, b5, b6, b7, RET] => Some(Ok((
            Value::Number(f64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])),
            9,
        ))),
        [BOOL, v, RET] => Some(Ok((Value::Bool(v != 0), 2))),
        [UNIT, RET] => Some(Ok((Value::Unit, 1))),
        [NONE, RET] => Some(Ok((Value::Option(None), 1))),
        _ => None,
    }
}

/// An executable bytecode unit: either a zero-allocation direct literal or shared lowered steps.
#[derive(Clone)]
pub(crate) enum ExecBody {
    Literal { code: Code, return_pc: usize },
    Steps(Rc<[Step]>),
}

impl ExecBody {
    #[inline]
    pub(crate) fn return_pc(&self) -> usize {
        match self {
            Self::Literal { return_pc, .. } => *return_pc,
            Self::Steps(s) => s.last().map_or(0, |st| st.pc),
        }
    }

    #[inline]
    pub(crate) fn run(&self, p: &Plan, scope: &mut dyn Scope) -> Result<Value, Trap> {
        match self {
            Self::Literal { code, .. } => eval_literal(p, &p.code_at(*code))
                .ok_or(Trap::Malformed { pc: 0 })?
                .map(|(v, _)| v),
            Self::Steps(s) => run(s, p, scope),
        }
    }
}

/// Deduplicated on-demand bytecode lowering table.
pub(super) struct StepArena {
    lower: Lower,
    bodies: Vec<Rc<[Step]>>,
    spans: Vec<Code>,
    by_span: BTreeMap<(u32, u32), u32>,
    by_hash: BTreeMap<u64, u32>,
}

impl StepArena {
    pub(super) fn new(lower: Lower) -> Self {
        Self {
            lower,
            bodies: Vec::new(),
            spans: Vec::new(),
            by_span: BTreeMap::new(),
            by_hash: BTreeMap::new(),
        }
    }

    /// Intern `code`, returning `(LITERAL_BODY, return_pc)` for direct literals without allocating.
    pub(super) fn intern_with_pc(&mut self, p: &Plan, code: Code) -> Result<(u32, u32), Trap> {
        let bytes = p.code_at(code);
        if let Some(pc) = literal_return_pc(&bytes) {
            return Ok((LITERAL_BODY, pc as u32));
        }
        let id = self.intern_steps(p, code)?;
        let pc = self.bodies[id as usize].last().map_or(0, |s| s.pc as u32);
        Ok((id, pc))
    }

    pub(super) fn intern_steps(&mut self, p: &Plan, code: Code) -> Result<u32, Trap> {
        let key = (code.offset, code.len);
        if let Some(&id) = self.by_span.get(&key) {
            return Ok(id);
        }
        let bytes = p.code_at(code);
        let hash = bytes.fnv64();
        if let Some(&id) = self.by_hash.get(&hash) {
            if p.code_at(self.spans[id as usize]) == bytes {
                self.by_span.insert(key, id);
                return Ok(id);
            }
        }
        let steps: Rc<[Step]> =
            Rc::from((self.lower)(&bytes).map_err(|_| Trap::Malformed { pc: 0 })?);
        let id = self.bodies.len() as u32;
        self.bodies.push(steps);
        self.spans.push(code);
        self.by_span.insert(key, id);
        self.by_hash.entry(hash).or_insert(id);
        Ok(id)
    }

    pub(super) fn steps_ref(&self, body_id: u32) -> &[Step] {
        &self.bodies[body_id as usize]
    }

    #[inline]
    pub(super) fn steps(&self, body_id: u32) -> Rc<[Step]> {
        self.bodies[body_id as usize].clone()
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    pub(super) fn exec(&self, body_id: u32, code: Code, return_pc: u32) -> ExecBody {
        if body_id == LITERAL_BODY {
            ExecBody::Literal {
                code,
                return_pc: return_pc as usize,
            }
        } else {
            ExecBody::Steps(self.steps(body_id))
        }
    }
}

/// Sparse 2-level cache mapping `fact_slot -> Option<Field>` for dictionary-indexed plans.
pub(super) struct PagedFields {
    pages: Vec<Option<Box<[Option<Option<Field>>; 256]>>>,
}

impl PagedFields {
    pub(super) fn new() -> Self {
        Self { pages: Vec::new() }
    }

    #[inline]
    pub(super) fn get(&self, id: u32) -> Option<Option<Field>> {
        let page = (id >> 8) as usize;
        self.pages.get(page)?.as_deref()?[(id & 255) as usize]
    }

    pub(super) fn insert(&mut self, id: u32, val: Option<Field>) {
        let page = (id >> 8) as usize;
        if page >= self.pages.len() {
            self.pages.resize_with(page + 1, || None);
        }
        let slot = self.pages[page].get_or_insert_with(|| Box::new([None; 256]));
        slot[(id & 255) as usize] = Some(val);
    }
}

const FIELD_CHUNK_CAP: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct NodeEntry {
    pub(super) chunk: u32,
    pub(super) start: u32,
    pub(super) len: u32,
    pub(super) stored: u32,
    pub(super) kind: LayoutKind,
}

#[derive(Clone, Copy)]
pub(super) struct FieldEntry {
    pub(super) field: Field,
    pub(super) binding: BindingsId,
    pub(super) body: u32,
}

pub(super) struct LazyNodes {
    index: PagedIndex,
    entries: Vec<NodeEntry>,
    pub(super) chunks: Vec<Vec<FieldEntry>>,
    pub(super) scratch: Vec<(Field, BindingsId)>,
}

impl LazyNodes {
    pub(super) fn new() -> Self {
        Self {
            index: PagedIndex::new(),
            entries: Vec::new(),
            chunks: Vec::new(),
            scratch: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub(super) fn get(&self, id: u32) -> Option<NodeEntry> {
        let idx = self.index.get(id)?;
        Some(self.entries[idx as usize])
    }

    #[inline]
    pub(super) fn slice(&self, entry: NodeEntry) -> &[FieldEntry] {
        if entry.len == 0 {
            return &[];
        }
        let start = entry.start as usize;
        &self.chunks[entry.chunk as usize][start..start + entry.len as usize]
    }

    pub(super) fn alloc_chunk(&mut self, needed: usize) -> (u32, usize) {
        if let Some((idx, last)) = self.chunks.iter().enumerate().last() {
            if last.len() + needed <= last.capacity() {
                return (idx as u32, last.len());
            }
        }
        let cap = FIELD_CHUNK_CAP.max(needed);
        let idx = self.chunks.len() as u32;
        self.chunks.push(Vec::with_capacity(cap));
        (idx, 0)
    }

    pub(super) fn commit(
        &mut self,
        id: u32,
        kind: LayoutKind,
        chunk: u32,
        start: u32,
        len: u32,
        stored: u32,
    ) -> NodeEntry {
        let entry = NodeEntry {
            chunk,
            start,
            len,
            stored,
            kind,
        };
        let idx = self.entries.len() as u32;
        self.entries.push(entry);
        self.index.insert(id, idx);
        entry
    }
}

#[derive(Clone, Copy)]
pub(super) struct RegionEntry {
    pub(super) subject: u32,
    pub(super) key: u32,
    pub(super) subject_pc: u32,
    pub(super) key_pc: u32,
    pub(super) computed: bool,
}

pub(super) struct LazyRegions {
    index: PagedIndex,
    entries: Vec<RegionEntry>,
}

impl LazyRegions {
    pub(super) fn new() -> Self {
        Self {
            index: PagedIndex::new(),
            entries: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub(super) fn get(&self, region: u32) -> Option<RegionEntry> {
        let idx = self.index.get(region)?;
        Some(self.entries[idx as usize])
    }

    pub(super) fn insert(&mut self, region: u32, entry: RegionEntry) {
        let idx = self.entries.len() as u32;
        self.entries.push(entry);
        self.index.insert(region, idx);
    }
}

pub(super) fn pack_scope(scope: ComponentScope) -> u32 {
    let arm = scope.slot_arm.map_or(SCOPE_NONE_ARM, |a| a.0);
    if scope.captured {
        arm | SCOPE_CAPTURED
    } else {
        arm
    }
}

pub(super) fn unpack_scope(raw: u32) -> ComponentScope {
    let captured = (raw & SCOPE_CAPTURED) != 0;
    let arm = raw & SCOPE_NONE_ARM;
    ComponentScope {
        captured,
        slot_arm: (arm != SCOPE_NONE_ARM).then_some(exact_plan::ArmsId(arm)),
    }
}

pub(super) struct LazyCalls {
    scopes: Vec<u32>,
    index: PagedIndex,
    entries: Vec<Rc<Call>>,
}

impl LazyCalls {
    pub(super) fn new(scopes: &[ComponentScope]) -> Self {
        Self {
            scopes: scopes.iter().copied().map(pack_scope).collect(),
            index: PagedIndex::new(),
            entries: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn scope(&self, id: u32) -> ComponentScope {
        unpack_scope(self.scopes[id as usize])
    }

    #[inline]
    pub(super) fn get(&self, id: u32) -> Option<Rc<Call>> {
        let idx = self.index.get(id)?;
        Some(self.entries[idx as usize].clone())
    }

    pub(super) fn insert(&mut self, id: u32, call: Rc<Call>) {
        let idx = self.entries.len() as u32;
        self.entries.push(call);
        self.index.insert(id, idx);
    }
}

impl super::Forest {
    pub(super) fn arm_slots(&self, arm: u32) -> &[(u32, exact_plan::SlotsId)] {
        if self.initializers.is_empty() {
            return &[];
        }
        let start = self.initializers.partition_point(|&(a, _)| a < arm);
        let end = start
            + self.initializers[start..]
                .iter()
                .take_while(|&&(a, _)| a == arm)
                .count();
        &self.initializers[start..end]
    }

    pub(super) fn has_initializers(&self, arm: u32) -> bool {
        !self.initializers.is_empty()
            && self
                .initializers
                .binary_search_by_key(&arm, |&(a, _)| a)
                .is_ok()
    }

    #[inline]
    pub(super) fn body_steps(&self, body_id: u32) -> Rc<[Step]> {
        self.bodies.borrow().steps(body_id)
    }

    pub(super) fn steps_for_entry(&self, p: &Plan, fe: FieldEntry) -> Result<Rc<[Step]>, Trap> {
        if fe.body != LITERAL_BODY {
            return Ok(self.body_steps(fe.body));
        }
        let mut bodies = self.bodies.borrow_mut();
        let id = bodies.intern_steps(p, p.binding(fe.binding).expr)?;
        Ok(bodies.steps(id))
    }

    pub(super) fn eval_code(
        &self,
        p: &Plan,
        code: Code,
        scope: &mut dyn Scope,
    ) -> Result<Value, Trap> {
        if let Some(res) = eval_literal(p, &p.code_at(code)) {
            return res.map(|(v, _)| v);
        }
        let steps = {
            let mut bodies = self.bodies.borrow_mut();
            let id = bodies.intern_steps(p, code)?;
            bodies.steps(id)
        };
        run(&steps, p, scope)
    }

    pub(super) fn eval_field_body(
        &self,
        p: &Plan,
        fe: FieldEntry,
        scope: &mut dyn Scope,
    ) -> Result<Value, Trap> {
        if fe.body == LITERAL_BODY {
            return eval_literal(p, &p.code_at(p.binding(fe.binding).expr))
                .ok_or(Trap::Malformed { pc: 0 })?
                .map(|(v, _)| v);
        }
        let steps = self.body_steps(fe.body);
        run(&steps, p, scope)
    }

    pub(super) fn ensure_node(&self, p: &Plan, id: u32) -> Result<NodeEntry, Trap> {
        if let Some(entry) = self.nodes.borrow().get(id) {
            return Ok(entry);
        }
        let mut raw = core::mem::take(&mut self.nodes.borrow_mut().scratch);
        let kind = match (self.resolver)(p, id, &mut raw) {
            Ok(kind) => kind,
            Err(_) => {
                raw.clear();
                self.nodes.borrow_mut().scratch = raw;
                return Err(Trap::Malformed { pc: 0 });
            }
        };
        let mut bodies = self.bodies.borrow_mut();
        let mut nodes = self.nodes.borrow_mut();
        if let Some(existing) = nodes.get(id) {
            raw.clear();
            nodes.scratch = raw;
            return Ok(existing);
        }
        let (chunk, start) = if raw.is_empty() {
            (0, 0)
        } else {
            nodes.alloc_chunk(raw.len())
        };
        let mut stored = 0u32;
        for &(field, binding) in &raw {
            let body = match bodies.intern_with_pc(p, p.binding(binding).expr) {
                Ok((body, _)) => body,
                Err(trap) => {
                    if !raw.is_empty() {
                        nodes.chunks[chunk as usize].truncate(start);
                    }
                    raw.clear();
                    nodes.scratch = raw;
                    return Err(trap);
                }
            };
            if !field.unsets_on_refusal() {
                stored += 1;
            }
            nodes.chunks[chunk as usize].push(FieldEntry {
                field,
                binding,
                body,
            });
        }
        let len = raw.len() as u32;
        raw.clear();
        nodes.scratch = raw;
        Ok(nodes.commit(id, kind, chunk, start as u32, len, stored))
    }

    pub(super) fn find_field(&self, entry: NodeEntry, binding: BindingsId) -> Option<FieldEntry> {
        let nodes = self.nodes.borrow();
        nodes
            .slice(entry)
            .iter()
            .copied()
            .find(|fe| fe.binding == binding)
    }

    pub(super) fn evaluate_node(
        &self,
        p: &Plan,
        id: u32,
        key: String,
        mut evaluate: impl FnMut(Field, BindingsId, Option<&[Step]>) -> Result<Option<Value>, Trap>,
    ) -> Result<exact_core::keyed::tree::Node<Value>, Trap> {
        let entry = self.ensure_node(p, id)?;
        let mut row = exact_core::keyed::text::Row {
            key,
            text: None,
            test_id: None,
        };
        let mut fields = Vec::with_capacity(entry.stored as usize);
        let nodes = self.nodes.borrow();
        let bodies = self.bodies.borrow();
        for &fe in nodes.slice(entry) {
            let steps = (fe.body != LITERAL_BODY).then(|| bodies.steps_ref(fe.body));
            let value = evaluate(fe.field, fe.binding, steps)?;
            match fe.field {
                Field::Text => row.text = value,
                Field::String(exact_core::scene_delta::StringProperty::TestId) => {
                    row.test_id = value
                }
                f => fields.push((f, value)),
            }
        }
        Ok(exact_core::keyed::tree::Node {
            row,
            declaration: id,
            kind: entry.kind,
            fields,
            children: Vec::new(),
        })
    }

    /// Evaluate a conditional (`When`/`Match`) region's subject without cloning `Rc<[Step]>`.
    pub(super) fn eval_branch_subject(
        &self,
        p: &Plan,
        region: u32,
        scope: &mut dyn Scope,
    ) -> Result<(Value, usize), Trap> {
        let entry = self.ensure_region(p, region)?;
        let r = p.regions.at(region as usize);
        let subject = if entry.subject == LITERAL_BODY {
            eval_literal(p, &p.code_at(r.subject))
                .ok_or(Trap::Malformed { pc: 0 })??
                .0
        } else {
            let bodies = self.bodies.borrow();
            run(bodies.steps_ref(entry.subject), p, scope)?
        };
        let subject = if entry.computed {
            exact_core_eval::one_nan(subject)
        } else {
            subject
        };
        Ok((subject, entry.subject_pc as usize))
    }

    fn ensure_region(&self, p: &Plan, region: u32) -> Result<RegionEntry, Trap> {
        if let Some(entry) = self.regions.borrow().get(region) {
            return Ok(entry);
        }
        let r = p.regions.at(region as usize);
        // A settled slot or derive, read whole, holds no number that is not finite.
        let held = match *p.code_at(r.subject) {
            [load, a, b, c, d, end] if end == Opcode::Return as u8 => {
                let id = u32::from_le_bytes([a, b, c, d]);
                load == Opcode::LoadSlot as u8
                    || (load == Opcode::LoadDerive as u8
                        && p.derives.get(id as usize).is_some_and(|d| !d.unsettled))
            }
            _ => false,
        };
        let (subject, subject_pc, key, key_pc) = {
            let mut bodies = self.bodies.borrow_mut();
            let (subject, subject_pc) = bodies.intern_with_pc(p, r.subject)?;
            let (key, key_pc) = if r.kind == exact_plan::RegionKind::Each {
                bodies.intern_with_pc(p, r.key)?
            } else {
                (NO_BODY, 0)
            };
            (subject, subject_pc, key, key_pc)
        };
        let entry = RegionEntry {
            subject,
            key,
            subject_pc,
            key_pc,
            computed: !held,
        };
        let mut regions = self.regions.borrow_mut();
        if let Some(existing) = regions.get(region) {
            return Ok(existing);
        }
        regions.insert(region, entry);
        Ok(entry)
    }

    pub(super) fn region_subject_pc(&self, p: &Plan, region: u32) -> Result<usize, Trap> {
        Ok(self.ensure_region(p, region)?.subject_pc as usize)
    }

    pub(super) fn region_exec(&self, p: &Plan, region: u32) -> Result<crate::Region, Trap> {
        let entry = self.ensure_region(p, region)?;
        let r = p.regions.at(region as usize);
        let bodies = self.bodies.borrow();
        let subject = bodies.exec(entry.subject, r.subject, entry.subject_pc);
        let key = (entry.key != NO_BODY).then(|| bodies.exec(entry.key, r.key, entry.key_pc));
        Ok(crate::Region {
            subject,
            key,
            computed: entry.computed,
        })
    }
}
