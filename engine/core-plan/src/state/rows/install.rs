//! A turn's patch is staged against the rows it changes before the commit: the readers,
//! the positions and the instances it leaves are built beside those that stand, and room
//! is made for the order it leaves. Installing it moves what was staged, so the commit
//! allocates nothing and a refused turn leaves every record as it was.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

/// What a patch leaves, built before the commit.
#[derive(Default)]
pub(super) struct Staged {
    pub(super) offsets: Option<Vec<(u32, i16, i16)>>,
    pub(super) row_bytes: Vec<(usize, usize)>,
    pub(super) readers: Option<readers::Readers>,
    pub(super) inner: Option<readers::Readers>,
    order: Option<Order>,
    /// The whole region's instances; a nested patch's are staged with its region's.
    live: Option<Instances<Value>>,
}

/// The order a turn leaves, with the positions it leaves.
struct Order {
    at: index::PositionMap,
    duplicates: bool,
    moves: Moves,
}

enum Moves {
    /// New occurrences pushed after the kept ones, into room the kept order has: the
    /// patch's entries for them, in order.
    Appended(Vec<usize>),
    /// The order cut to its first occurrences.
    Truncated(usize),
    /// Each position filled from where its occurrence stands or from the patch's entry.
    Moved {
        sources: Vec<Source>,
        before: Vec<Option<Kept>>,
        after: Vec<Kept>,
    },
}

#[derive(Clone, Copy)]
enum Source {
    Kept(usize),
    Patch(usize),
}

impl Patch {
    /// The instances after this patch and its nested patches, staged from `previous`.
    fn staged_live(&mut self, previous: &Instances<Value>) -> Instances<Value> {
        if self.all_replaced && self.nested.is_empty() {
            return core::mem::take(&mut self.live);
        }
        fn apply(patch: &mut Patch, live: &mut Instances<Value>) {
            live.patch(
                &patch.replaced,
                &patch.dropped,
                core::mem::take(&mut patch.live),
            );
            for (_, _, nested) in &mut patch.nested {
                apply(nested, live);
            }
        }
        let mut live = previous.clone();
        apply(self, &mut live);
        live
    }
}

impl Rows {
    /// Stage everything `patch` changes, before the commit.
    pub(crate) fn prepare_install(&self, patch: &mut Patch, previous: &Instances<Value>) {
        if patch.kept.is_empty()
            && patch.nested.is_empty()
            && patch.order.is_none()
            && patch.runs.is_none()
            && patch.replaced.is_empty()
            && patch.dropped.is_empty()
            && patch.live.is_empty()
        {
            return;
        }
        self.prepare(patch);
        let live = patch.staged_live(previous);
        #[cfg(test)]
        let live = if self.copy_live { live.copied() } else { live };
        patch.staged.live = Some(live);
    }

    /// Stage the readers and the order `patch` leaves, its nested patches' first.
    fn prepare(&self, patch: &mut Patch) {
        type ReaderEdits = BTreeMap<usize, Vec<(alloc::rc::Rc<str>, bool)>>;
        let mut reader_edits = ReaderEdits::new();
        let mut inner_edits = ReaderEdits::new();
        let queue = |edits: &mut ReaderEdits,
                     id: &alloc::rc::Rc<str>,
                     before: &BTreeSet<usize>,
                     after: &BTreeSet<usize>| {
            if before == after {
                return;
            }
            for &cell in before.symmetric_difference(after) {
                edits
                    .entry(cell)
                    .or_default()
                    .push((alloc::rc::Rc::clone(id), after.contains(&cell)));
            }
        };
        let nested_cells = |kept: Option<&Kept>| {
            let mut cells = BTreeSet::new();
            for n in kept.into_iter().flat_map(|k| &k.nested) {
                n.rows.cells(None, &mut cells);
            }
            cells
        };
        let empty = BTreeSet::new();
        for (id, new) in &patch.kept {
            let after = new.as_ref();
            if patch.all_replaced && after.is_none() {
                continue;
            }
            let old = (!patch.all_replaced).then(|| self.get(id)).flatten();
            let same_reads = matches!(
                (old, after),
                (Some(o), Some(a)) if alloc::rc::Rc::ptr_eq(&o.reads, &a.reads)
            );
            if !same_reads {
                queue(
                    &mut reader_edits,
                    id,
                    old.map_or(&empty, |k| &*k.reads),
                    after.map_or(&empty, |k| &*k.reads),
                );
            }
            if old.is_some_and(|k| !k.nested.is_empty())
                || after.is_some_and(|k| !k.nested.is_empty())
            {
                queue(
                    &mut inner_edits,
                    id,
                    &nested_cells(old),
                    &nested_cells(after),
                );
            }
        }
        let mut nested_edits = BTreeMap::<_, BTreeMap<_, _>>::new();
        for (id, at, nested) in &mut patch.nested {
            let kept = self.get(id).expect("kept occurrence");
            kept.nested[*at].rows.prepare(nested);
            nested_edits
                .entry(id.as_str())
                .or_default()
                .insert(*at, nested);
        }
        for (id, edits) in nested_edits {
            let (mut before, mut after) = (BTreeSet::new(), BTreeSet::new());
            let kept = self.get(id).expect("kept occurrence");
            for (at, n) in kept.nested.iter().enumerate() {
                n.rows.cells(None, &mut before);
                n.rows.cells(edits.get(&at).map(|p| &**p), &mut after);
            }
            queue(&mut inner_edits, &kept.identity, &before, &after);
        }
        let apply = |base: &readers::Readers, edits: ReaderEdits| {
            (patch.all_replaced || !edits.is_empty()).then(|| {
                let mut next = if patch.all_replaced {
                    readers::Readers::default()
                } else {
                    base.clone()
                };
                next.apply_edits(edits);
                next
            })
        };
        patch.staged.readers = apply(&self.readers, reader_edits);
        patch.staged.inner = apply(&self.inner, inner_edits);
        patch.staged.order = self.stage_order(patch);
    }

    /// The order and positions `patch` leaves, or none where it leaves the order as it is.
    fn stage_order(&self, patch: &Patch) -> Option<Order> {
        if patch.order.is_none() && patch.runs.is_none() {
            return None;
        }
        let entries: BTreeMap<&str, usize> = (patch.kept.iter().enumerate())
            .filter(|(_, (_, kept))| kept.is_some())
            .map(|(j, (id, _))| (&**id, j))
            .collect();
        let source = |position: usize| match entries.get(&*self.kept[position].identity) {
            Some(&j) => Source::Patch(j),
            None => Source::Kept(position),
        };
        let moved = |sources: Vec<Source>, room: usize| {
            let kept = sources
                .iter()
                .any(|s| matches!(s, Source::Kept(_)))
                .then_some(self.kept.len())
                .unwrap_or(0);
            Moves::Moved {
                before: Vec::with_capacity(kept),
                after: Vec::with_capacity(room.max(sources.len())),
                sources,
            }
        };
        if let Some(order) = &patch.order {
            let mut at = index::PositionMap::default();
            for (i, id) in order.iter().enumerate() {
                at.insert(alloc::rc::Rc::clone(id), i);
            }
            let sources = (order.iter())
                .map(|id| match entries.get(&**id) {
                    Some(&j) => Source::Patch(j),
                    None => Source::Kept(self.at[id]),
                })
                .collect();
            return Some(Order {
                at,
                duplicates: order.iter().any(|id| id.starts_with('d')),
                moves: moved(sources, 0),
            });
        }
        let runs = patch.runs.as_ref()?;
        let (old, new) = (self.kept.len(), runs.len);
        let mut at = self.at.clone();
        for (id, kept) in &patch.kept {
            if kept.is_none() {
                at.remove(id);
            }
        }
        let inserted = |at: &mut index::PositionMap| {
            for (position, id) in &runs.inserted {
                at.insert(alloc::rc::Rc::clone(id), *position);
            }
        };
        let moves = if runs.runs == [(0, 0, old)] {
            inserted(&mut at);
            let mut fresh = runs.inserted.clone();
            fresh.sort_unstable_by_key(|&(position, _)| position);
            let fresh = fresh.iter().map(|(_, id)| entries[&**id]);
            if self.kept.capacity() >= new {
                Moves::Appended(fresh.collect())
            } else {
                // Room for as many again, as a vector grows, so appends stay O(1) each.
                let sources = (0..old).map(source).chain(fresh.map(Source::Patch));
                moved(sources.collect(), 2 * old)
            }
        } else if runs.inserted.is_empty() && runs.runs == [(0, 0, new)] && new <= old {
            for kept in &self.kept[new..] {
                at.remove(&kept.identity);
            }
            if (new == 0 && self.kept.capacity() > 0)
                || (self.kept.capacity() > 64 && new * 4 < self.kept.capacity())
            {
                moved((0..new).map(source).collect(), 0)
            } else {
                Moves::Truncated(new)
            }
        } else {
            let mut sources = vec![Source::Kept(0); new];
            for &(o, n, l) in &runs.runs {
                for k in 0..l {
                    sources[n + k] = source(o + k);
                    if o != n {
                        at.insert(alloc::rc::Rc::clone(&self.kept[o + k].identity), n + k);
                    }
                }
            }
            inserted(&mut at);
            for (position, id) in &runs.inserted {
                sources[*position] = Source::Patch(entries[&**id]);
            }
            moved(sources, 0)
        };
        Some(Order {
            at,
            duplicates: self.duplicates,
            moves,
        })
    }

    /// Install a committed turn's patch: every record moves in as it was staged.
    pub fn install(&mut self, mut patch: Patch, live: &mut Instances<Value>) {
        #[cfg(test)]
        {
            self.replaced = patch.replaced.len();
        }
        #[cfg(test)]
        if self.stage_late {
            let live = patch.staged.live.take();
            self.prepare(&mut patch);
            patch.staged.live = live;
        }
        let staged = core::mem::take(&mut patch.staged);
        // A full publication replaces every projected position in one commit.
        if let Some(projection) = &mut self.projection {
            if let Some(offsets) = staged.offsets {
                if projection.offsets != offsets {
                    projection.revision += 1;
                    projection.offsets = offsets;
                }
            } else {
                self.projection = None;
            }
        }
        if let Some(staged) = staged.live {
            *live = staged;
        }
        if let Some(readers) = staged.readers {
            self.readers = readers;
        }
        if let Some(inner) = staged.inner {
            self.inner = inner;
        }
        let mut fresh = patch.kept;
        match staged.order {
            None => self.replace(&mut fresh, usize::MAX),
            Some(Order {
                at,
                duplicates,
                moves,
            }) => {
                match moves {
                    Moves::Appended(entries) => {
                        let len = self.kept.len();
                        self.replace(&mut fresh, len);
                        for j in entries {
                            let kept = fresh[j].1.take().expect("an inserted occurrence");
                            self.kept.push(kept);
                        }
                    }
                    Moves::Truncated(len) => {
                        self.kept.truncate(len);
                        self.replace(&mut fresh, len);
                    }
                    Moves::Moved {
                        sources,
                        mut before,
                        mut after,
                    } => {
                        if before.capacity() > 0 {
                            before.extend(self.kept.drain(..).map(Some));
                        }
                        for source in sources {
                            let kept = match source {
                                Source::Kept(i) => before[i].take(),
                                Source::Patch(j) => fresh[j].1.take(),
                            };
                            after.push(kept.expect("a kept occurrence"));
                        }
                        self.kept = after;
                    }
                }
                self.at = at;
                self.duplicates = duplicates;
                if self.kept.is_empty() {
                    self.width = None;
                }
            }
        }
        if let Some(subject) = patch.subject {
            self.subject = subject;
        }
        for (i, bytes) in staged.row_bytes {
            self.kept[i].bytes = bytes;
        }
        self.bytes = patch.bytes;
        for (identity, k, nested) in patch.nested {
            let i = self.at[&identity];
            let kept = &mut self.kept[i];
            let before = kept.nested[k].rows.bytes;
            kept.nested[k].rows.install(nested, live);
            kept.bytes = kept.bytes - before + kept.nested[k].rows.bytes;
        }
    }

    /// Put each rendered occurrence the patch holds where it stands, below `len`.
    fn replace(&mut self, fresh: &mut [(alloc::rc::Rc<str>, Option<Kept>)], len: usize) {
        for (identity, kept) in fresh {
            if let Some(&i) = self.at.get(identity).filter(|&&i| i < len) {
                if let Some(kept) = kept.take() {
                    self.kept[i] = kept;
                }
            }
        }
    }
}
