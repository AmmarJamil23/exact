//! A navigation panel defers its children until its first selection (LLP 1190 C4).
//! Like [`Forest::render`] and [`Forest::occurrence`], this traversal lets the caller
//! keep a keyed region that is a node's only content. Ordinary nested rows that
//! need a panel gate or component call render with their parent. List windows
//! keep their own renderer. Only products with the panel link use this traversal.
use super::{
    address, within_tracking, CallerScope, Enclosing, Forest, Fresh, Hook, Keyed, Link, Rendered,
    ScopePath, Sole,
};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::keyed::instances::{Context, Instances, LocalWrites};
use exact_core::keyed::schedule::{Group, Site};
use exact_core::keyed::tree::Node;
use exact_core_eval::{run, ReadSite, Scope, Trap};
use exact_plan::{NodesId, Opcode, Plan, RegionKind, Value};

/// How a node stands at a gate.
#[derive(Clone, Copy, PartialEq)]
pub enum Stand {
    /// No node of the gate's.
    Free,
    /// The gate's node, its children rendered.
    Open,
    /// The gate's node, its children held back.
    Held,
}

/// Whether a node's children render where it stands.
pub trait Gate {
    /// How the node declared `id` stands at `path`.
    fn holds(
        &mut self,
        id: u32,
        path: &str,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
    ) -> Stand;
}

/// What a render through `G` carries down the forest.
struct Walk<'a, 'h, G> {
    forest: &'a Forest,
    p: &'a Plan,
    previous: &'a Instances<Value>,
    writes: &'a LocalWrites<Value>,
    gate: &'a mut G,
    /// The bytes the render's rows charge, together.
    budget: crate::Budget,
    /// Keeps a keyed region that is a node's only content, where the caller keeps them.
    keep: Option<&'a mut (dyn Sole + 'h)>,
    /// How many open nodes of the gate's enclose the node being rendered.
    inside: usize,
    track_owned: bool,
}

/// A whole render, as [`Forest::render`], through `gate`.
pub fn render<G: Gate>(
    forest: &Forest,
    p: &Plan,
    scope: &mut dyn Scope,
    previous: &Instances<Value>,
    writes: &LocalWrites<Value>,
    gate: &mut G,
    hook: &mut Hook<'_>,
) -> Result<(Vec<Node<Value>>, Instances<Value>), Trap> {
    let mut walk = Walk {
        forest,
        p,
        previous,
        writes,
        gate,
        budget: crate::Budget(0),
        track_owned: hook.as_deref().is_some_and(Sole::tracks_owned),
        keep: hook.as_deref_mut(),
        inside: 0,
    };
    let (mut live, mut rows) = (Instances::default(), Vec::new());
    let at = (forest.tree.root, "");
    walk.append(
        at,
        scope,
        &Context::default(),
        &mut live,
        &mut rows,
        ScopePath::default(),
    )?;
    Ok((rows, live))
}

/// One occurrence of the keyed region `region`, as [`Forest::occurrence`] renders it,
/// through `gate`. A nested row renders with the panel or component it belongs to.
#[allow(clippy::too_many_arguments)]
pub fn occurrence<G: Gate>(
    forest: &Forest,
    (region, path): (u32, &str),
    context: &Context<Value>,
    p: &Plan,
    scope: &mut dyn Scope,
    (previous, writes): (&Instances<Value>, &LocalWrites<Value>),
    live: &mut Instances<Value>,
    (keyed, index): (&Keyed, usize),
    gate: &mut G,
    hook: &mut Hook<'_>,
) -> Result<Rendered, Trap> {
    let earlier = scope.reads().map(core::mem::take);
    let mut walk = Walk {
        forest,
        p,
        previous,
        writes,
        gate,
        budget: crate::Budget(0),
        track_owned: hook.as_deref().is_some_and(Sole::tracks_owned),
        keep: hook.as_deref_mut(),
        inside: 0,
    };
    let mut rows = Vec::new();
    let frame = Enclosing {
        region,
        value: Some(keyed.item.clone()),
        index: Some(index),
        context: context.clone(),
        lazy: None,
    };
    let at = (region, 0, path, keyed.identity.as_str());
    let result = (|| {
        if let Some(keep) = walk.keep.as_deref_mut() {
            keep.charge_outer(p, keyed.bytes)?;
        }
        walk.arm(
            at,
            frame,
            scope,
            context,
            live,
            &mut rows,
            ScopePath::default(),
        )
    })();
    let reads = crate::finish_reads(scope, earlier);
    result.map_err(|e| e.at(ReadSite::Region(region)))?;
    Ok(Rendered {
        nodes: rows,
        reads,
        bytes: walk.budget.0 + keyed.bytes,
    })
}

impl<G: Gate> Walk<'_, '_, G> {
    fn outer_pc(&mut self, bytes: usize, pc: usize) -> Result<(), Trap> {
        self.budget.charge_pc(bytes, pc)?;
        if let Some(keep) = self.keep.as_deref_mut() {
            keep.charge_outer(self.p, bytes)?;
        }
        Ok(())
    }

    /// One branch of a region: `(region, branch, path, key)`, in the frame `frame` encloses,
    /// its state entered and its nodes appended to `rows`.
    #[allow(clippy::too_many_arguments)]
    fn arm(
        &mut self,
        (region, branch, path, key): (u32, usize, &str, &str),
        frame: Enclosing,
        scope: &mut dyn Scope,
        context: &Context<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        let i = region as usize;
        let Some(arm) = self.p.regions.at(i).arms.iter().nth(branch) else {
            return Ok(());
        };
        let prefix = format!("{path}:{}:{key}", key.len());
        let subject_pc = self.forest.region_subject_pc(self.p, region)?;
        self.outer_pc(prefix.len(), subject_pc)?;
        let next = arm.0 as usize;
        let inner = if self.forest.scoped(next) {
            live.enter_in(
                self.previous,
                self.writes,
                context,
                prefix.clone(),
                frame.value.clone(),
                frame.index,
                Some(region),
                || {
                    let mut item = frame.item(scope, self.track_owned);
                    self.forest.initialize_arm(next, self.p, &mut item)
                },
            )?
        } else {
            context.clone()
        };
        let frame = Enclosing {
            context: inner.clone(),
            ..frame
        };
        let link = self.keep.is_some().then(|| Link {
            frame: frame.clone(),
            up: slots.chain,
        });
        within_tracking(
            core::slice::from_ref(&frame),
            scope,
            self.track_owned,
            |scope| {
                let at = (Group::Arm(arm.0), prefix.as_str());
                self.append(
                    at,
                    scope,
                    &inner,
                    live,
                    rows,
                    ScopePath {
                        chain: link.as_ref(),
                        ..slots
                    },
                )
            },
        )
    }

    /// The children of `group` at `prefix`, appended to `rows`.
    fn append(
        &mut self,
        (group, prefix): (Group, &str),
        scope: &mut dyn Scope,
        context: &Context<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        let forest = self.forest;
        let children = forest.tree.children(group);
        let split = !children.is_empty() && scope.siblings().is_some();
        for (position, &packed) in children.iter().enumerate() {
            let path = format!("{prefix}/{position}");
            if split
                && self
                    .budget
                    .reuse(scope, position, &path, rows.len(), &mut self.keep)
            {
                continue;
            }
            match packed.unpack() {
                Site::Node(id) => {
                    if !self.p.node(NodesId(id)).handlers.is_empty() {
                        live.bind(path.clone(), id, context);
                    }
                    self.outer_pc(path.len(), 0)?;
                    let p = self.p;
                    let mut node =
                        forest.evaluate_node(p, id, path.clone(), |field, bid, steps| {
                            let value = if let Some(steps) = steps {
                                if field.unsets_on_refusal() {
                                    crate::text_steps(steps, p, scope, &mut self.budget)
                                        .and_then(|v| super::charge_binding(&mut self.keep, p, v))
                                } else {
                                    run(steps, p, scope).and_then(|v| {
                                        self.outer_pc(
                                            v.text_len(),
                                            steps.last().map_or(0, |s| s.pc),
                                        )?;
                                        Ok(Some(exact_core_eval::one_nan(v)))
                                    })
                                }
                            } else {
                                let (v, pc) =
                                    super::eval_literal(p, &p.code_at(p.binding(bid).expr))
                                        .ok_or(Trap::Malformed { pc: 0 })
                                        .and_then(|r| r)
                                        .map_err(|e| e.at(ReadSite::Binding(bid)))?;
                                if field.unsets_on_refusal() {
                                    if !v.is_str() {
                                        return Err(Trap::TypeMismatch {
                                            pc,
                                            op: Opcode::Return,
                                        }
                                        .at(ReadSite::Binding(bid)));
                                    }
                                    self.outer_pc(v.text_len(), pc)
                                        .map_err(|e| e.at(ReadSite::Binding(bid)))?;
                                    Ok(Some(v))
                                } else {
                                    self.outer_pc(v.text_len(), pc)
                                        .map_err(|e| e.at(ReadSite::Binding(bid)))?;
                                    Ok(Some(exact_core_eval::one_nan(v)))
                                }
                            };
                            value.map_err(|e| e.at(ReadSite::Binding(bid)))
                        })?;
                    let stand = (self.gate).holds(id, &path, self.previous, self.writes, live);
                    let sole = forest.sole(p, Group::Node(id));
                    let needs_parent =
                        slots.call.is_some() || stand != Stand::Free || self.inside != 0;
                    match (sole, self.keep.as_deref_mut()) {
                        _ if stand == Stand::Held => {}
                        (Some(region), Some(keep)) if keep.keeps(p, region, needs_parent) => {
                            let site = slots.site(region, path, context);
                            let (children, bytes) =
                                keep.render(forest, site, p, scope, self.writes, live)?;
                            self.budget
                                .charge_pc(bytes, 0)
                                .map_err(|e| e.at(ReadSite::Region(region)))?;
                            node.children = children;
                        }
                        _ => {
                            let open = usize::from(stand == Stand::Open);
                            self.inside += open;
                            let at = (Group::Node(id), path.as_str());
                            let below =
                                self.append(at, scope, context, live, &mut node.children, slots);
                            self.inside -= open;
                            below?;
                        }
                    }
                    rows.push(node);
                }
                Site::Branch(i) => self
                    .branch(i, &path, scope, context, live, rows, slots)
                    .map_err(|e| e.at(ReadSite::Region(i)))?,
                Site::Use(id) => {
                    let mut call = forest.enter_component(
                        self.p,
                        (id, &path, slots),
                        CallerScope {
                            context,
                            base: scope,
                            track_owned: self.track_owned,
                        },
                        self.previous,
                        self.writes,
                        live,
                    )?;
                    let child = call.frame.context.clone();
                    self.append(
                        (call.body, &call.path),
                        &mut call.frame,
                        &child,
                        live,
                        rows,
                        ScopePath::enter(&call.link),
                    )?;
                }
                Site::Slot(slot_idx) => {
                    let sl = self.p.component_slots.at(slot_idx as usize);
                    if let Some((context, fill_arm, caller_path)) =
                        slots.fill(sl.def.0, self.keep.as_deref())
                    {
                        let slot_path = address(&path, &format!("s{slot_idx}"));
                        let mut caller = CallerScope {
                            context,
                            base: scope,
                            track_owned: self.track_owned,
                        };
                        let at = (Group::Arm(fill_arm), slot_path.as_str());
                        self.append(at, &mut caller, context, live, rows, caller_path)?;
                    }
                }
            }
            if split {
                self.budget.finish(scope, position, rows.len(), &self.keep);
            }
        }
        Ok(())
    }

    /// The region `region` at `path`: the branch its subject takes, or each item of a keyed
    /// one, as the region's visit renders them.
    #[allow(clippy::too_many_arguments)]
    fn branch(
        &mut self,
        region: u32,
        path: &str,
        scope: &mut dyn Scope,
        context: &Context<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Node<Value>>,
        slots: ScopePath<'_>,
    ) -> Result<(), Trap> {
        if self.p.regions.at(region as usize).kind == RegionKind::Each {
            let row = self.forest.region_exec(self.p, region)?;
            if let Some(key) = &row.key {
                // Every key is charged to the shared budget before any item renders, as
                // `Region::visit` charges them.
                let (forest, p) = (self.forest, self.p);
                let key_pc = key.return_pc();
                let charge = |bytes| self.outer_pc(bytes, key_pc);
                let items = forest.charged_occurrences(region, p, scope, &Fresh, charge)?;
                for (index, keyed) in items.keyed {
                    let frame = Enclosing {
                        region,
                        value: Some(keyed.item),
                        index: Some(index),
                        context: Default::default(),
                        lazy: None,
                    };
                    let at = (region, 0, path, keyed.identity.as_str());
                    self.arm(at, frame, scope, context, live, rows, slots)?;
                }
                return Ok(());
            }
        }
        let (subject, subject_pc) = self.forest.eval_branch_subject(self.p, region, scope)?;
        let mismatch = Trap::TypeMismatch {
            pc: subject_pc,
            op: Opcode::Return,
        };
        let (branch, value) = match self.p.regions.at(region as usize).kind {
            RegionKind::Match => match &subject {
                Value::Option(some) => (usize::from(some.is_none()), some.as_deref().cloned()),
                _ => return Err(mismatch),
            },
            _ => (usize::from(!subject.as_bool().ok_or(mismatch)?), None),
        };
        let frame = Enclosing {
            region,
            value,
            index: None,
            context: Default::default(),
            lazy: None,
        };
        let key = if branch == 0 { "0" } else { "1" };
        self.arm(
            (region, branch, path, key),
            frame,
            scope,
            context,
            live,
            rows,
            slots,
        )
    }
}
