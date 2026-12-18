//! A forest's root sites have independent lexical scopes. Keep their direct
//! row counts and dependencies in declaration order. The mounted collections
//! already hold the rows, so a clean site needs no second copy of its tree.
use super::*;
use alloc::{boxed::Box, collections::BTreeSet};

/// A whole render's subscriptions. Window and panel selection reads can
/// fall outside the independent sites. Keep those cells separately.
pub struct Subscriptions {
    cells: Box<[usize]>,
    siblings: Option<Box<Siblings>>,
}

impl Subscriptions {
    pub fn new(reads: BTreeSet<usize>, siblings: Option<Box<Siblings>>) -> Self {
        Self {
            cells: reads.into_iter().collect(),
            siblings: siblings.filter(|s| !s.parts.is_empty()),
        }
    }

    pub fn reads_any(&self, changed: &BTreeSet<usize>) -> bool {
        if changed.is_empty() {
            return false;
        }
        changed
            .iter()
            .any(|cell| self.cells.binary_search(cell).is_ok())
            || self
                .siblings
                .as_ref()
                .is_some_and(|s| s.parts.iter().any(|part| !changed.is_disjoint(&part.reads)))
    }

    /// Stage reads and frame writes together. Even an unread local must
    /// reach its owner so the next event sees the new value.
    pub fn candidate<V>(
        &self,
        changed: &BTreeSet<usize>,
        writes: &instances::LocalWrites<V>,
    ) -> Box<Siblings> {
        let Some(siblings) = &self.siblings else {
            return Box::default();
        };
        let mut parts = siblings.parts.clone();
        for part in &mut parts {
            part.old_rows = part.rows;
            part.reuse = !part.volatile && changed.is_disjoint(&part.reads);
        }
        // Root sites start with an empty context. All descendants, including
        // slot fills, share their first /position, before any keyed payload.
        for address in writes.keys() {
            let owner = address
                .strip_prefix('/')
                .and_then(|path| path.split_once(['/', ':']))
                .and_then(|(position, _)| position.parse::<usize>().ok());
            let Some(part) = owner.and_then(|i| parts.get_mut(i)) else {
                return Box::default();
            };
            part.reuse = false;
        }
        if !parts.iter().any(|p| p.reuse && p.rows != 0) {
            return Box::default();
        }
        Box::new(Siblings {
            parts,
            ..Siblings::default()
        })
    }

    /// A design change can replace bindings without a graph write.
    pub fn invalidate(&mut self) {
        if self.siblings.is_some() {
            *self = Self::new(self.all(), None);
        }
    }

    fn all(&self) -> BTreeSet<usize> {
        let mut cells: BTreeSet<_> = self.cells.iter().copied().collect();
        if let Some(siblings) = &self.siblings {
            siblings.restore(&mut cells);
        }
        cells
    }
}

impl core::fmt::Debug for Subscriptions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.all().fmt(f)
    }
}

#[derive(Default)]
pub struct Siblings {
    parts: Vec<Part>,
    earlier: BTreeSet<usize>,
    start: (usize, usize),
    disabled: bool,
    volatile: bool,
}

#[derive(Clone, Default)]
struct Part {
    reads: Rc<BTreeSet<usize>>,
    bytes: usize,
    rows: usize,
    old_rows: usize,
    reuse: bool,
    volatile: bool,
}

impl Siblings {
    /// A non-cell input or journal entry must be replayed on the next render.
    pub fn invalidate(&mut self) {
        self.volatile = true;
    }

    fn restore(&self, reads: &mut BTreeSet<usize>) {
        for part in &self.parts {
            reads.extend(part.reads.iter().copied());
        }
    }

    /// Panel selection needs every node. A pass that skipped any site must
    /// start again, and a pass with waiting panels cannot seed reuse.
    pub fn require_complete(&mut self, reads: &mut BTreeSet<usize>) -> bool {
        self.restore(reads);
        let retry = self.reused();
        self.parts.clear();
        self.disabled = true;
        retry
    }

    pub(super) fn reused(&self) -> bool {
        self.parts.iter().any(|part| part.reuse)
    }

    pub fn begin(
        &mut self,
        index: usize,
        reads: &mut BTreeSet<usize>,
        rows: usize,
        bytes: &mut usize,
        limit: usize,
    ) -> bool {
        if self.disabled {
            return false;
        }
        if index == self.parts.len() {
            self.parts.push(Part::default());
        }
        let part = &mut self.parts[index];
        // If the old charge no longer fits, execute normally to report the
        // exact binding and PC of the first charge that crosses the limit.
        if part.reuse && part.bytes <= limit.saturating_sub(*bytes) {
            *bytes += part.bytes;
            return true;
        }
        part.reuse = false;
        self.earlier = core::mem::take(reads);
        self.start = (rows, *bytes);
        false
    }

    pub fn finish(&mut self, index: usize, reads: &mut BTreeSet<usize>, rows: usize, bytes: usize) {
        if self.disabled {
            return;
        }
        let part = &mut self.parts[index];
        core::mem::swap(reads, &mut self.earlier);
        part.reads = Rc::new(core::mem::take(&mut self.earlier));
        part.rows = rows - self.start.0;
        part.bytes = bytes - self.start.1;
        part.volatile = core::mem::take(&mut self.volatile);
    }

    /// The old and new offsets include retained spans. Only slots in
    /// rendered spans need to be looked up or have their fields replaced.
    pub(super) fn place<V: Clone>(
        &self,
        turn: &mut Turn<'_>,
        parent: SlotId,
        nodes: &mut [Node<V>],
        previous: &Instances<V>,
        next: &mut Instances<V>,
        text: fn(&V) -> &str,
    ) -> Result<Vec<SlotId>, CoreFault> {
        let current = turn.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        let (mut before, mut after) = (0usize, 0usize);
        let mut replaced = Vec::new();
        let mut dropped = Vec::new();
        let mut positions = Vec::with_capacity(nodes.len());
        for (index, part) in self.parts.iter().enumerate() {
            if !part.reuse {
                replaced.push(alloc::format!("/{index}"));
                for at in before..before + part.old_rows {
                    dropped.push(current.order().select_logical(at as u32)?);
                }
                for at in after..after + part.rows {
                    positions.push(u32::try_from(at).map_err(|_| CoreFault::IntegerOverflow)?);
                }
            }
            before += part.old_rows;
            after += part.rows;
        }
        if before != current.order().len() as usize || positions.len() != nodes.len() {
            return Err(CoreFault::InvalidPlan);
        }
        let roots = dropped.len();
        let mut at = 0;
        while previous.has_fields() && at < dropped.len() {
            if let Some(children) = turn.collection(dropped[at]) {
                dropped.extend(children.iter());
            }
            at += 1;
        }
        let rows = nodes
            .iter_mut()
            .map(|node| take_fields(node, text))
            .collect();
        turn.replace_sites(parent, rows, Some((&dropped[..roots], &positions)))?;
        *next = previous.staged_roots(&replaced, &dropped, core::mem::take(next));
        let placed = turn.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        positions
            .into_iter()
            .map(|at| placed.order().select_logical(at))
            .collect()
    }
}
